use std::time::{Duration, Instant};

use ash::vk;

use crate::bc7_atlas::Bc7AtlasManager;
use crate::data::{BackdropCompositePush, BlurPush, PassLayer, SrgbPremulResolvePush};
use crate::deferred_destroy::DeferredDestroyQueue;
use crate::device::{Gpu, GpuError, MemoryKind};
use crate::external_texture::ExternalTextureManager;
use crate::frame::{FrameStats, RenderTarget, image_barrier};
use crate::pipeline::Pipelines;
use crate::suballocator::SubAllocation;
use crate::texture_blur::{KawasePassKind, TextureBlurPlan, TextureBlurSourceKey};
use crate::video::VideoSurfaceManager;

pub const MAX_BACKDROP_TIERS: usize = 4;

pub(crate) const MAX_BACKDROP_BLUR_LEVELS: usize = 5;

const BLUR_BUCKET_PX: u32 = 256;

pub(crate) const DEFAULT_BLUR_IDLE_RECLAIM_FRAMES: u32 = 120;

pub(crate) const DEFAULT_BLUR_IDLE_RECLAIM_DURATION: Duration = Duration::from_secs(5);

#[cfg(test)]
pub(crate) const BACKDROP_BLUR_BYTES_PER_PIXEL: u64 = 4;

#[must_use]
pub(crate) const fn select_backdrop_blur_format() -> vk::Format {
    vk::Format::R8G8B8A8_UNORM
}

#[must_use]
pub(crate) fn backdrop_blur_pyramid_level_dimensions(
    width: u32,
    height: u32,
    levels: usize,
) -> Vec<(u32, u32)> {
    let alloc_full_w = blur_bucket_dim(width);
    let alloc_full_h = blur_bucket_dim(height);
    let mut dims = Vec::with_capacity(levels);
    for lvl in 0..levels {
        let shift = (lvl + 1) as u32;
        dims.push((
            (alloc_full_w >> shift).max(1),
            (alloc_full_h >> shift).max(1),
        ));
    }
    dims
}

#[cfg(test)]
#[must_use]
pub(crate) fn backdrop_blur_pyramid_bytes(
    width: u32,
    height: u32,
    levels: usize,
    bytes_per_pixel: u64,
) -> u64 {
    backdrop_blur_pyramid_level_dimensions(width, height, levels)
        .into_iter()
        .fold(0u64, |acc, (w, h)| {
            acc.saturating_add(
                u64::from(w)
                    .saturating_mul(u64::from(h))
                    .saturating_mul(bytes_per_pixel),
            )
        })
}

#[must_use]
pub(crate) fn backdrop_blur_plan(radius: f32, width: u32, height: u32) -> (usize, f32) {
    if !radius.is_finite() || radius <= 0.0 || width == 0 || height == 0 {
        return (0, 0.0);
    }
    let sigma = radius.clamp(1.0, 96.0);
    let mut max_levels = 1usize;
    for lvl in 2..=MAX_BACKDROP_BLUR_LEVELS {
        if (width >> lvl) >= 2 && (height >> lvl) >= 2 {
            max_levels = lvl;
        } else {
            break;
        }
    }
    const MAX_UNIT_VAR: f32 = 1.833_333_4 * 1.5 * 1.5 + 0.75;
    let target_var = sigma * sigma;
    let mut levels = max_levels;
    for lvl in 1..=max_levels {
        let geom = ((1u32 << (2 * lvl)) - 1) as f32 / 3.0;
        if MAX_UNIT_VAR * geom >= target_var {
            levels = lvl;
            break;
        }
    }
    let geom = ((1u32 << (2 * levels)) - 1) as f32 / 3.0;
    let unit_var = target_var / geom;
    let offset = ((unit_var - 0.75).max(0.0) / 1.833_333_4)
        .sqrt()
        .clamp(0.5, 1.75);
    (levels, offset)
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BackdropRequest {
    pub rect: [f32; 4],
    pub radius: f32,
    pub corner_radii: [f32; 4],
    pub layer_key_prefix: u64,
    pub split_z: u16,
    pub tint_color: [f32; 4],
    pub luminosity_opacity: f32,
    pub noise_opacity: f32,
    pub saturation: f32,
    pub corner_n: f32,
    pub fade_opacity: f32,
}

impl BackdropRequest {
    #[inline]
    #[must_use]
    pub fn with_corner_n(mut self, n: f32) -> Self {
        self.corner_n = unbound_math::corner::canonicalize_corner_n(n);
        self
    }

    #[inline]
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.fade_opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self
    }
}

impl Default for BackdropRequest {
    fn default() -> Self {
        Self {
            rect: [0.0; 4],
            radius: 0.0,
            corner_radii: [0.0; 4],
            layer_key_prefix: (PassLayer::Overlay as u64) << 56,
            split_z: 0,
            tint_color: [0.0; 4],
            luminosity_opacity: 0.0,
            noise_opacity: 0.0,
            saturation: 0.0,
            corner_n: unbound_math::corner::CORNER_N_ROUND,
            fade_opacity: 1.0,
        }
    }
}

#[must_use]
pub(crate) fn backdrop_overlay_split_tiers(
    backdrops: &[BackdropRequest],
) -> ([u16; MAX_BACKDROP_TIERS], usize) {
    let mut tiers = [0u16; MAX_BACKDROP_TIERS];
    let mut count = 0usize;
    let mut all_pos: Vec<u16> = backdrops
        .iter()
        .map(|b| b.split_z)
        .filter(|&z| z > 0)
        .collect();
    all_pos.sort_unstable();
    all_pos.dedup();
    for z in all_pos.into_iter().take(MAX_BACKDROP_TIERS) {
        tiers[count] = z;
        count += 1;
    }
    (tiers, count)
}

#[must_use]
#[allow(dead_code)]
pub(crate) fn backdrop_overlay_split_z(backdrops: &[BackdropRequest]) -> Option<u16> {
    let (tiers, count) = backdrop_overlay_split_tiers(backdrops);
    (count > 0).then_some(tiers[0])
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct BackdropBlurPyramidKey {
    pub levels: usize,
    pub offset_bits: u32,
}

impl BackdropBlurPyramidKey {
    #[must_use]
    pub fn from_plan(levels: usize, offset: f32) -> Self {
        let normalized = if offset == 0.0 { 0.0_f32 } else { offset };
        Self {
            levels,
            offset_bits: normalized.to_bits(),
        }
    }

    #[must_use]
    pub const fn offset(self) -> f32 {
        f32::from_bits(self.offset_bits)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackdropPyramidGroup {
    pub key: BackdropBlurPyramidKey,
    pub request_indices: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TierBackdropPyramidPlan {
    pub groups: Vec<BackdropPyramidGroup>,
    pub ordered_composites: Vec<(usize, usize)>,
}

impl TierBackdropPyramidPlan {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ordered_composites.is_empty()
    }

    #[must_use]
    pub fn pyramid_count(&self) -> usize {
        self.groups.len()
    }

    #[must_use]
    pub fn composite_count(&self) -> usize {
        self.ordered_composites.len()
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct BackdropBlurStats {
    pub tier_count: u32,
    pub kawase_pyramid_count: u32,
    pub composite_count: u32,
}

#[inline]
const fn backdrop_matches_tier(request: &BackdropRequest, tier_z: u16) -> bool {
    request.split_z == tier_z
}

fn plan_backdrop_pyramids_filtered(
    backdrops: &[BackdropRequest],
    width: u32,
    height: u32,
    mut predicate: impl FnMut(&BackdropRequest) -> bool,
) -> TierBackdropPyramidPlan {
    if backdrops.is_empty() || width == 0 || height == 0 {
        return TierBackdropPyramidPlan::default();
    }
    let mut plan = TierBackdropPyramidPlan::default();
    for (req_idx, request) in backdrops.iter().enumerate() {
        if !predicate(request) {
            continue;
        }
        let (levels, offset) = backdrop_blur_plan(request.radius, width, height);
        if levels == 0 {
            continue;
        }
        let key = BackdropBlurPyramidKey::from_plan(levels, offset);
        let group_idx = if let Some(idx) = plan.groups.iter().position(|g| g.key == key) {
            plan.groups[idx].request_indices.push(req_idx);
            idx
        } else {
            let idx = plan.groups.len();
            plan.groups.push(BackdropPyramidGroup {
                key,
                request_indices: vec![req_idx],
            });
            idx
        };
        plan.ordered_composites.push((req_idx, group_idx));
    }
    plan
}

#[must_use]
pub fn plan_tier_backdrop_pyramids(
    backdrops: &[BackdropRequest],
    width: u32,
    height: u32,
    tier_z: u16,
    _include_above_tier: bool,
) -> TierBackdropPyramidPlan {
    plan_backdrop_pyramids_filtered(backdrops, width, height, |request| {
        backdrop_matches_tier(request, tier_z)
    })
}

#[must_use]
pub(crate) fn plan_all_backdrop_pyramids(
    backdrops: &[BackdropRequest],
    width: u32,
    height: u32,
) -> TierBackdropPyramidPlan {
    plan_backdrop_pyramids_filtered(backdrops, width, height, |_| true)
}

#[must_use]
pub fn plan_frame_backdrop_stats(
    backdrops: &[BackdropRequest],
    width: u32,
    height: u32,
) -> BackdropBlurStats {
    if backdrops.is_empty() || width == 0 || height == 0 {
        return BackdropBlurStats::default();
    }
    let mut stats = BackdropBlurStats::default();
    let (tiers, tier_count) = backdrop_overlay_split_tiers(backdrops);
    if tier_count > 0 {
        for &tier_z in &tiers[..tier_count] {
            let plan = plan_tier_backdrop_pyramids(backdrops, width, height, tier_z, false);
            if !plan.is_empty() {
                stats.tier_count = stats.tier_count.saturating_add(1);
                stats.kawase_pyramid_count = stats
                    .kawase_pyramid_count
                    .saturating_add(plan.pyramid_count() as u32);
                stats.composite_count = stats
                    .composite_count
                    .saturating_add(plan.composite_count() as u32);
            }
        }
        if backdrops.iter().any(|b| b.split_z == 0) {
            let plan = plan_tier_backdrop_pyramids(backdrops, width, height, 0, false);
            if !plan.is_empty() {
                stats.tier_count = stats.tier_count.saturating_add(1);
                stats.kawase_pyramid_count = stats
                    .kawase_pyramid_count
                    .saturating_add(plan.pyramid_count() as u32);
                stats.composite_count = stats
                    .composite_count
                    .saturating_add(plan.composite_count() as u32);
            }
        }
    } else {
        let plan = plan_all_backdrop_pyramids(backdrops, width, height);
        if !plan.is_empty() {
            stats.tier_count = 1;
            stats.kawase_pyramid_count = plan.pyramid_count() as u32;
            stats.composite_count = plan.composite_count() as u32;
        }
    }
    stats
}

#[must_use]
pub(crate) fn capped_blur_output_extent_with_limit(
    width: u32,
    height: u32,
    max_extent: u32,
) -> (u32, u32) {
    let w = width.max(1);
    let h = height.max(1);
    let cap = max_extent.max(1);
    let long_edge = w.max(h);
    if long_edge <= cap {
        return (w, h);
    }
    let scale = cap as f32 / long_edge as f32;
    let out_w = ((w as f32 * scale).round() as u32).clamp(1, cap);
    let out_h = ((h as f32 * scale).round() as u32).clamp(1, cap);
    (out_w, out_h)
}

#[inline]
const fn blur_bucket_dim(dim: u32) -> u32 {
    let clamped = if dim == 0 { 1 } else { dim };
    clamped.div_ceil(BLUR_BUCKET_PX) * BLUR_BUCKET_PX
}

#[inline]
fn blur_uv_rect(logical: (u32, u32), alloc: (u32, u32)) -> [f32; 4] {
    let w = (logical.0 as f32 / alloc.0.max(1) as f32).clamp(0.0, 1.0);
    let h = (logical.1 as f32 / alloc.1.max(1) as f32).clamp(0.0, 1.0);
    [0.0, 0.0, w, h]
}

fn create_suballocated_blur_image(
    gpu: &Gpu,
    width: u32,
    height: u32,
    vk_format: vk::Format,
    usage: vk::ImageUsageFlags,
) -> Result<
    (
        vk::Image,
        SubAllocation<vk::DeviceMemory>,
        vk::ImageView,
        u64,
    ),
    GpuError,
> {
    let device = &gpu.device;
    // SAFETY: 仅创建 2D OPTIMAL 离屏图像，所有权由调用方存入 `BlurTexture`。
    let image = unsafe {
        device.create_image(
            &vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(vk_format)
                .extent(vk::Extent3D {
                    width: width.max(1),
                    height: height.max(1),
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(usage)
                .initial_layout(vk::ImageLayout::UNDEFINED),
            None,
        )?
    };
    // SAFETY: `image` 刚刚由同一设备创建且尚未销毁。
    let requirements = unsafe { device.get_image_memory_requirements(image) };
    let Some(type_index) =
        gpu.memory_type_index_for_bits(requirements.memory_type_bits, MemoryKind::DeviceLocal)
    else {
        // SAFETY: 图像尚未绑定或提交，失败时立即销毁避免泄漏。
        unsafe { device.destroy_image(image, None) };
        return Err(GpuError::Allocation("no device-local memory".into()));
    };
    let alloc = match gpu.allocate_image_memory(requirements, type_index) {
        Ok(alloc) => alloc,
        Err(err) => {
            // SAFETY: 图像尚未绑定或提交，失败时立即销毁避免泄漏。
            unsafe { device.destroy_image(image, None) };
            return Err(err);
        }
    };
    // SAFETY: `alloc` 由满足 `requirements` 的设备本地块分配，偏移量已对齐。
    if let Err(err) = unsafe { device.bind_image_memory(image, alloc.memory, alloc.offset) } {
        // SAFETY: 绑定失败时清理刚创建的图像并归还子分配。
        unsafe { device.destroy_image(image, None) };
        gpu.free_suballocation(alloc);
        return Err(GpuError::from(err));
    }
    let view_info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D)
        .format(vk_format)
        .subresource_range(
            vk::ImageSubresourceRange::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .base_mip_level(0)
                .level_count(1)
                .base_array_layer(0)
                .layer_count(1),
        );
    // SAFETY: `image` 已成功绑定内存且格式与视图一致。
    let view = match unsafe { device.create_image_view(&view_info, None) } {
        Ok(view) => view,
        Err(err) => {
            // SAFETY: 视图创建失败时清理图像并归还子分配。
            unsafe { device.destroy_image(image, None) };
            gpu.free_suballocation(alloc);
            return Err(GpuError::from(err));
        }
    };
    Ok((image, alloc, view, requirements.size))
}

struct BlurTexture {
    desc: unbound_graph::TextureDesc,
    vk_format: vk::Format,
    image: vk::Image,
    alloc: SubAllocation<vk::DeviceMemory>,
    view: vk::ImageView,
    allocation_bytes: u64,
}

#[derive(Clone, Debug)]
struct PendingTextureBlur {
    source_slot: u32,
    source_uv_rect: [f32; 4],
    dst_slot: u32,
    plan: TextureBlurPlan,
    dst_newly_created: bool,
}

struct GlyphWeightAttachment {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    layout: vk::ImageLayout,
    allocation_bytes: u64,
}

impl GlyphWeightAttachment {
    fn new(gpu: &Gpu, width: u32, height: u32) -> Result<Self, GpuError> {
        let w = width.max(1);
        let h = height.max(1);
        // SAFETY: 创建同尺寸 `R8_UNORM` 颜色/采样图像，仅在透明预乘 Resolve 路径使用。
        let (image, memory, view, allocation_bytes) = unsafe {
            RenderTarget::create_image_sized(
                gpu,
                w,
                h,
                crate::pipeline::GLYPH_WEIGHT_FORMAT,
                vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                false,
            )?
        };
        Ok(Self {
            image,
            memory,
            view,
            layout: vk::ImageLayout::UNDEFINED,
            allocation_bytes,
        })
    }

    unsafe fn destroy(self, gpu: &Gpu) {
        // SAFETY: 调用方保证已无在飞命令缓冲区引用该字形权重附件。
        unsafe {
            gpu.device.destroy_image_view(self.view, None);
            gpu.device.destroy_image(self.image, None);
            gpu.device.free_memory(self.memory, None);
        }
    }
}

struct BackdropScratch {
    format: vk::Format,
    width: u32,
    height: u32,
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    layout: vk::ImageLayout,
    allocation_bytes: u64,
    glyph_weight: Option<GlyphWeightAttachment>,
}

impl BackdropScratch {
    fn new(
        gpu: &Gpu,
        format: vk::Format,
        width: u32,
        height: u32,
        with_glyph_weight: bool,
    ) -> Result<Self, GpuError> {
        let w = width.max(1);
        let h = height.max(1);
        // SAFETY: 仅创建带 SAMPLED 与 TRANSFER_SRC 用途的离屏颜色缓冲，供外接交换链含背板模糊或 Resolve 时使用。
        let (image, memory, view, allocation_bytes) = unsafe {
            RenderTarget::create_image_sized(
                gpu,
                w,
                h,
                format,
                vk::ImageUsageFlags::COLOR_ATTACHMENT
                    | vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::TRANSFER_SRC,
                false,
            )?
        };
        let glyph_weight = if with_glyph_weight {
            match GlyphWeightAttachment::new(gpu, w, h) {
                Ok(gw) => Some(gw),
                Err(err) => {
                    // SAFETY: 刚分配尚未提交至任何命令缓冲区，失败时立即清理颜色附件避免泄漏。
                    unsafe {
                        gpu.device.destroy_image_view(view, None);
                        gpu.device.destroy_image(image, None);
                        gpu.device.free_memory(memory, None);
                    }
                    return Err(err);
                }
            }
        } else {
            None
        };
        Ok(Self {
            format,
            width: w,
            height: h,
            image,
            memory,
            view,
            layout: vk::ImageLayout::UNDEFINED,
            allocation_bytes,
            glyph_weight,
        })
    }

    const fn total_allocation_bytes(&self) -> u64 {
        let gw = match &self.glyph_weight {
            Some(g) => g.allocation_bytes,
            None => 0,
        };
        self.allocation_bytes.saturating_add(gw)
    }

    unsafe fn destroy(self, gpu: &Gpu) {
        // SAFETY: 调用方保证已无在飞命令缓冲区引用该中转附件。
        unsafe {
            if let Some(gw) = self.glyph_weight {
                gw.destroy(gpu);
            }
            gpu.device.destroy_image_view(self.view, None);
            gpu.device.destroy_image(self.image, None);
            gpu.device.free_memory(self.memory, None);
        }
    }
}

struct BlurTargets {
    pool: unbound_graph::OffscreenPool,
    prior_pool_creations: u64,
    textures: Vec<Option<BlurTexture>>,
    deferred_destroys: DeferredDestroyQueue<BlurTexture>,
    pending_releases: Vec<unbound_graph::PooledTexture>,
    set_cursor: usize,
    graph: unbound_graph::CompiledGraph,
}

impl BlurTargets {
    fn new() -> Self {
        Self {
            pool: unbound_graph::OffscreenPool::new(),
            prior_pool_creations: 0,
            textures: Vec::new(),
            deferred_destroys: DeferredDestroyQueue::new(),
            pending_releases: Vec::new(),
            set_cursor: 0,
            graph: Self::compile_graph(),
        }
    }

    #[must_use]
    fn has_active_textures(&self) -> bool {
        self.textures.iter().any(Option::is_some)
    }

    #[must_use]
    fn creation_count(&self) -> u64 {
        self.prior_pool_creations
            .saturating_add(self.pool.creation_count())
    }

    fn defer_reclaim_all(&mut self, current_frame: u64, frames_in_flight: u32) -> usize {
        let mut deferred = 0usize;
        for texture in self.textures.drain(..).flatten() {
            self.deferred_destroys
                .defer(current_frame, frames_in_flight, texture);
            deferred += 1;
        }
        self.pending_releases.clear();
        self.prior_pool_creations = self
            .prior_pool_creations
            .saturating_add(self.pool.creation_count());
        self.pool = unbound_graph::OffscreenPool::new();
        deferred
    }

    fn reap_retired(&mut self, gpu: &Gpu, completed_frame: u64) {
        self.deferred_destroys
            .drain_ready_with(completed_frame, |old| {
                // SAFETY: 对应帧围栏已退役，旧模糊图像不再被 GPU 引用。
                unsafe {
                    gpu.device.destroy_image_view(old.view, None);
                    gpu.device.destroy_image(old.image, None);
                }
                gpu.free_suballocation(old.alloc);
            });
    }

    fn compile_graph() -> unbound_graph::CompiledGraph {
        use unbound_graph::{PassKind, RenderGraph, TextureDesc, TextureFormat, TextureRole};

        let mut graph = RenderGraph::new();
        let desc = TextureDesc::new(1, 1, TextureFormat::Rgba8);
        let scene = graph.add_texture(desc, TextureRole::External);
        let half = graph.add_texture(desc, TextureRole::Transient);
        let full = graph.add_texture(desc, TextureRole::Transient);
        graph.add_pass(
            "blur-down",
            PassKind::Blur { radius: 20 },
            &[scene],
            &[half],
        );
        graph.add_pass("blur-up", PassKind::Blur { radius: 20 }, &[half], &[full]);
        graph.add_pass(
            "backdrop-composite",
            PassKind::Composite,
            &[full, scene],
            &[scene],
        );
        graph.compile().unwrap_or(unbound_graph::CompiledGraph {
            passes: Vec::new(),
            lifetimes: Vec::new(),
        })
    }

    fn ensure(
        &mut self,
        gpu: &Gpu,
        slot: u32,
        desc: unbound_graph::TextureDesc,
        current_frame: u64,
        frames_in_flight: u32,
    ) -> Result<(vk::ImageView, vk::Image, bool), GpuError> {
        let vk_format = match desc.format {
            unbound_graph::TextureFormat::Rgba8 => vk::Format::R8G8B8A8_UNORM,
            unbound_graph::TextureFormat::Rgba16f => vk::Format::R16G16B16A16_SFLOAT,
            unbound_graph::TextureFormat::R8 => vk::Format::R8_UNORM,
        };
        self.ensure_with_format(gpu, slot, desc, vk_format, current_frame, frames_in_flight)
    }

    fn ensure_with_format(
        &mut self,
        gpu: &Gpu,
        slot: u32,
        desc: unbound_graph::TextureDesc,
        vk_format: vk::Format,
        current_frame: u64,
        frames_in_flight: u32,
    ) -> Result<(vk::ImageView, vk::Image, bool), GpuError> {
        let index = slot as usize;
        if self.textures.len() <= index {
            self.textures.resize_with(index + 1, || None);
        }
        if let Some(texture) = &self.textures[index]
            && texture.desc == desc
            && texture.vk_format == vk_format
        {
            return Ok((texture.view, texture.image, false));
        }
        if let Some(old) = self.textures[index].take() {
            self.deferred_destroys
                .defer(current_frame, frames_in_flight, old);
        }
        let (image, alloc, view, allocation_bytes) = create_suballocated_blur_image(
            gpu,
            desc.width,
            desc.height,
            vk_format,
            vk::ImageUsageFlags::SAMPLED
                | vk::ImageUsageFlags::STORAGE
                | vk::ImageUsageFlags::TRANSFER_SRC,
        )?;
        self.textures[index] = Some(BlurTexture {
            desc,
            vk_format,
            image,
            alloc,
            view,
            allocation_bytes,
        });
        Ok((view, image, true))
    }

    unsafe fn destroy(&mut self, gpu: &Gpu) {
        self.deferred_destroys.drain_all_with(|texture| {
            // SAFETY: 调用方保证设备已空闲。
            unsafe {
                gpu.device.destroy_image_view(texture.view, None);
                gpu.device.destroy_image(texture.image, None);
            }
            gpu.free_suballocation(texture.alloc);
        });
        for texture in self.textures.drain(..).flatten() {
            // SAFETY: 调用方保证设备已空闲。
            unsafe {
                gpu.device.destroy_image_view(texture.view, None);
                gpu.device.destroy_image(texture.image, None);
            }
            gpu.free_suballocation(texture.alloc);
        }
    }
}

pub(crate) struct BackdropBlurPipeline {
    blur: BlurTargets,
    pending_texture_blurs: Vec<PendingTextureBlur>,
    backdrop_scratch: Option<BackdropScratch>,
    deferred_scratch_destroys: DeferredDestroyQueue<BackdropScratch>,
    using_backdrop_scratch: bool,
    using_glyph_weight: bool,
    idle_reclaim_frames: u32,
    idle_reclaim_duration: Duration,
    blur_idle_frames: u32,
    blur_idle_since: Option<Instant>,
    scratch_idle_frames: u32,
    scratch_idle_since: Option<Instant>,
    last_frame_stats: BackdropBlurStats,
}

impl core::fmt::Debug for BackdropBlurPipeline {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("BackdropBlurPipeline")
            .field("pool_creations", &self.blur.creation_count())
            .field("pending_texture_blurs", &self.pending_texture_blurs.len())
            .field("using_backdrop_scratch", &self.using_backdrop_scratch)
            .field("using_glyph_weight", &self.using_glyph_weight)
            .field("idle_reclaim_frames", &self.idle_reclaim_frames)
            .field("idle_reclaim_duration", &self.idle_reclaim_duration)
            .field("blur_idle_frames", &self.blur_idle_frames)
            .field("blur_idle_since", &self.blur_idle_since)
            .field("scratch_idle_frames", &self.scratch_idle_frames)
            .field("scratch_idle_since", &self.scratch_idle_since)
            .field("last_frame_stats", &self.last_frame_stats)
            .field(
                "deferred_scratch_destroys",
                &self.deferred_scratch_destroys.len(),
            )
            .finish_non_exhaustive()
    }
}

impl Default for BackdropBlurPipeline {
    fn default() -> Self {
        Self::new()
    }
}

impl BackdropBlurPipeline {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            blur: BlurTargets::new(),
            pending_texture_blurs: Vec::new(),
            backdrop_scratch: None,
            deferred_scratch_destroys: DeferredDestroyQueue::new(),
            using_backdrop_scratch: false,
            using_glyph_weight: false,
            idle_reclaim_frames: DEFAULT_BLUR_IDLE_RECLAIM_FRAMES,
            idle_reclaim_duration: DEFAULT_BLUR_IDLE_RECLAIM_DURATION,
            blur_idle_frames: 0,
            blur_idle_since: None,
            scratch_idle_frames: 0,
            scratch_idle_since: None,
            last_frame_stats: BackdropBlurStats::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn set_idle_reclaim_frames(&mut self, frames: u32) {
        self.idle_reclaim_frames = frames;
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn idle_reclaim_frames(&self) -> u32 {
        self.idle_reclaim_frames
    }

    #[cfg(test)]
    pub(crate) fn set_idle_reclaim_duration(&mut self, duration: Duration) {
        self.idle_reclaim_duration = duration;
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn idle_reclaim_duration(&self) -> Duration {
        self.idle_reclaim_duration
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn blur_idle_frames(&self) -> u32 {
        self.blur_idle_frames
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn scratch_idle_frames(&self) -> u32 {
        self.scratch_idle_frames
    }

    fn should_reclaim_idle(
        &self,
        idle_frames: u32,
        idle_since: Option<Instant>,
        now: Instant,
    ) -> bool {
        let frame_hit = self.idle_reclaim_frames > 0 && idle_frames >= self.idle_reclaim_frames;
        let wall_hit = !self.idle_reclaim_duration.is_zero()
            && idle_since.is_some_and(|since| {
                now.saturating_duration_since(since) >= self.idle_reclaim_duration
            });
        frame_hit || wall_hit
    }

    #[cfg(test)]
    pub(crate) fn reclaim_idle_if_expired(
        &mut self,
        frame_index: u64,
        frames_in_flight: u32,
        now: Instant,
    ) -> bool {
        if self.idle_reclaim_duration.is_zero() {
            return false;
        }
        let mut reclaimed = false;
        if self.backdrop_scratch.is_some()
            && self.scratch_idle_since.is_some_and(|since| {
                now.saturating_duration_since(since) >= self.idle_reclaim_duration
            })
        {
            if let Some(old) = self.backdrop_scratch.take() {
                self.deferred_scratch_destroys
                    .defer(frame_index, frames_in_flight, old);
            }
            self.scratch_idle_frames = 0;
            self.scratch_idle_since = None;
            reclaimed = true;
        }
        if self.blur.has_active_textures()
            && self.blur_idle_since.is_some_and(|since| {
                now.saturating_duration_since(since) >= self.idle_reclaim_duration
            })
        {
            self.blur.defer_reclaim_all(frame_index, frames_in_flight);
            self.blur_idle_frames = 0;
            self.blur_idle_since = None;
            reclaimed = true;
        }
        reclaimed
    }

    #[must_use]
    pub(crate) fn pool_creation_count(&self) -> u64 {
        self.blur.creation_count()
    }

    #[must_use]
    pub(crate) const fn last_frame_stats(&self) -> BackdropBlurStats {
        self.last_frame_stats
    }

    #[must_use]
    pub(crate) const fn last_frame_kawase_pyramid_count(&self) -> u32 {
        self.last_frame_stats.kawase_pyramid_count
    }

    #[must_use]
    pub(crate) fn vram_bytes(&self) -> u64 {
        let pool_active = self
            .blur
            .textures
            .iter()
            .flatten()
            .fold(0u64, |acc, tex| acc.saturating_add(tex.allocation_bytes));
        let pool_deferred = self
            .blur
            .deferred_destroys
            .iter()
            .fold(0u64, |acc, tex| acc.saturating_add(tex.allocation_bytes));
        let scratch_active = self
            .backdrop_scratch
            .as_ref()
            .map_or(0, BackdropScratch::total_allocation_bytes);
        let scratch_deferred = self.deferred_scratch_destroys.iter().fold(0u64, |acc, s| {
            acc.saturating_add(s.total_allocation_bytes())
        });
        pool_active
            .saturating_add(pool_deferred)
            .saturating_add(scratch_active)
            .saturating_add(scratch_deferred)
    }

    #[must_use]
    pub(crate) fn inventory(&self) -> (Vec<BlurTargetInfo>, Option<BackdropScratchInfo>, u64) {
        let targets: Vec<BlurTargetInfo> = self
            .blur
            .textures
            .iter()
            .enumerate()
            .filter_map(|(slot, opt)| {
                opt.as_ref().map(|tex| BlurTargetInfo {
                    slot,
                    width: tex.desc.width,
                    height: tex.desc.height,
                    format: tex.vk_format,
                    allocation_bytes: tex.allocation_bytes,
                })
            })
            .collect();
        let scratch = self.backdrop_scratch.as_ref().map(|s| BackdropScratchInfo {
            width: s.width,
            height: s.height,
            format: s.format,
            allocation_bytes: s.total_allocation_bytes(),
            active_this_frame: self.using_backdrop_scratch,
        });
        let pool_deferred = self
            .blur
            .deferred_destroys
            .iter()
            .fold(0u64, |acc, tex| acc.saturating_add(tex.allocation_bytes));
        let scratch_deferred = self.deferred_scratch_destroys.iter().fold(0u64, |acc, s| {
            acc.saturating_add(s.total_allocation_bytes())
        });
        (
            targets,
            scratch,
            pool_deferred.saturating_add(scratch_deferred),
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Frame setup requires GPU handle, external target metadata, backdrop/scratch/glyph-weight toggles, and frame retirement parameters"
    )]
    pub(crate) fn begin_frame(
        &mut self,
        gpu: &Gpu,
        external_color: Option<(vk::Image, vk::ImageView, u32, u32)>,
        external_color_format: vk::Format,
        has_backdrops: bool,
        needs_scratch: bool,
        needs_glyph_weight: bool,
        frame_index: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        self.blur.set_cursor = 0;
        self.using_backdrop_scratch = false;
        self.using_glyph_weight = false;
        self.last_frame_stats = BackdropBlurStats::default();
        let now = Instant::now();
        if let Some((_, _, ext_w, ext_h)) = external_color
            && needs_scratch
            && ext_w > 0
            && ext_h > 0
        {
            self.ensure_backdrop_scratch(
                gpu,
                external_color_format,
                ext_w,
                ext_h,
                needs_glyph_weight,
                frame_index,
                frames_in_flight,
            )?;
            self.using_backdrop_scratch = true;
            self.using_glyph_weight = needs_glyph_weight;
            self.scratch_idle_frames = 0;
            self.scratch_idle_since = None;
        } else if self.backdrop_scratch.is_some() {
            self.scratch_idle_frames = self.scratch_idle_frames.saturating_add(1);
            let since = *self.scratch_idle_since.get_or_insert(now);
            if self.should_reclaim_idle(self.scratch_idle_frames, Some(since), now) {
                if let Some(old) = self.backdrop_scratch.take() {
                    self.deferred_scratch_destroys
                        .defer(frame_index, frames_in_flight, old);
                }
                self.scratch_idle_frames = 0;
                self.scratch_idle_since = None;
            }
        } else {
            self.scratch_idle_frames = 0;
            self.scratch_idle_since = None;
        }

        let blur_active = has_backdrops || !self.pending_texture_blurs.is_empty();
        if blur_active {
            self.blur_idle_frames = 0;
            self.blur_idle_since = None;
        } else if self.blur.has_active_textures() {
            self.blur_idle_frames = self.blur_idle_frames.saturating_add(1);
            let since = *self.blur_idle_since.get_or_insert(now);
            if self.should_reclaim_idle(self.blur_idle_frames, Some(since), now) {
                self.blur.defer_reclaim_all(frame_index, frames_in_flight);
                self.blur_idle_frames = 0;
                self.blur_idle_since = None;
            }
        } else {
            self.blur_idle_frames = 0;
            self.blur_idle_since = None;
        }
        Ok(())
    }

    #[must_use]
    pub(crate) const fn is_using_scratch(&self) -> bool {
        self.using_backdrop_scratch
    }

    #[must_use]
    pub(crate) fn active_scratch_info(
        &self,
    ) -> Option<(vk::Image, vk::ImageView, u32, u32, vk::ImageLayout)> {
        if !self.using_backdrop_scratch {
            return None;
        }
        self.backdrop_scratch
            .as_ref()
            .map(|s| (s.image, s.view, s.width, s.height, s.layout))
    }

    pub(crate) fn set_scratch_layout(&mut self, layout: vk::ImageLayout) {
        if self.using_backdrop_scratch
            && let Some(scratch) = &mut self.backdrop_scratch
        {
            scratch.layout = layout;
        }
    }

    #[must_use]
    pub(crate) const fn is_using_glyph_weight(&self) -> bool {
        self.using_glyph_weight
    }

    #[must_use]
    pub(crate) fn active_glyph_weight_info(
        &self,
    ) -> Option<(vk::Image, vk::ImageView, vk::ImageLayout)> {
        if !self.using_glyph_weight {
            return None;
        }
        self.backdrop_scratch
            .as_ref()
            .and_then(|s| s.glyph_weight.as_ref())
            .map(|gw| (gw.image, gw.view, gw.layout))
    }

    pub(crate) fn set_glyph_weight_layout(&mut self, layout: vk::ImageLayout) {
        if self.using_glyph_weight
            && let Some(scratch) = &mut self.backdrop_scratch
            && let Some(gw) = &mut scratch.glyph_weight
        {
            gw.layout = layout;
        }
    }

    pub(crate) fn finish_frame_scratch_copy(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        external_color: Option<(vk::Image, vk::ImageView, u32, u32)>,
        external_present: bool,
    ) {
        if !self.using_backdrop_scratch {
            return;
        }
        let (Some((ext_image, _, ext_w, ext_h)), Some(scratch)) =
            (external_color, self.backdrop_scratch.as_mut())
        else {
            return;
        };
        let pre_copy = [
            image_barrier(
                scratch.image,
                scratch.layout,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                vk::PipelineStageFlags2::TRANSFER,
                vk::AccessFlags2::TRANSFER_READ,
                false,
            ),
            external_scratch_copy_init_barrier(ext_image),
        ];
        let copy_region = [vk::ImageCopy::default()
            .src_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .dst_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .extent(vk::Extent3D {
                width: ext_w.min(scratch.width),
                height: ext_h.min(scratch.height),
                depth: 1,
            })];
        let final_layout = if external_present {
            vk::ImageLayout::PRESENT_SRC_KHR
        } else {
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL
        };
        let (dst_stage, dst_access) = if external_present {
            (
                vk::PipelineStageFlags2::BOTTOM_OF_PIPE,
                vk::AccessFlags2::NONE,
            )
        } else {
            (
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            )
        };
        let post_copy = [image_barrier(
            ext_image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            final_layout,
            vk::PipelineStageFlags2::TRANSFER,
            vk::AccessFlags2::TRANSFER_WRITE,
            dst_stage,
            dst_access,
            false,
        )];
        // SAFETY: scratch 与交换链图像同尺寸同格式，拷贝后按需转至 PRESENT_SRC_KHR。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&pre_copy),
            );
            gpu.device.cmd_copy_image(
                cmd,
                scratch.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                ext_image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &copy_region,
            );
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&post_copy),
            );
        }
        scratch.layout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Recording the sRGB premul resolve pass requires device, command buffer, pipelines, frame slot, and external attachment presentation state"
    )]
    pub(crate) fn finish_frame_srgb_premul_resolve(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        pipelines: &mut Pipelines,
        resolve_pipeline: vk::Pipeline,
        frame_slot: usize,
        external_color: Option<(vk::Image, vk::ImageView, u32, u32)>,
        external_present: bool,
        external_shader_read_only: bool,
        nominal_backdrop_linear: [f32; 4],
    ) -> Result<(), GpuError> {
        if !self.using_backdrop_scratch {
            return Ok(());
        }
        let (Some((ext_image, ext_view, ext_w, ext_h)), Some(scratch)) =
            (external_color, self.backdrop_scratch.as_mut())
        else {
            return Ok(());
        };
        let Some(gw) = scratch.glyph_weight.as_mut() else {
            return Err(GpuError::InvalidArgument(
                "missing glyph_weight attachment when srgb_premul_resolve is active".to_string(),
            ));
        };
        let w = ext_w.min(scratch.width).max(1);
        let h = ext_h.min(scratch.height).max(1);

        let set_index = self.blur.set_cursor;
        self.blur.set_cursor = self.blur.set_cursor.saturating_add(1);
        let desc_set = pipelines.ensure_blur_set(gpu, frame_slot, set_index)?;
        // SAFETY: 当前帧槽位前序提交已退役，且 `set_index` 在本帧内唯一递增。
        unsafe {
            pipelines.update_srgb_premul_resolve_set(
                gpu,
                frame_slot,
                set_index,
                scratch.view,
                gw.view,
            );
        }

        let pre_resolve = [
            image_barrier(
                scratch.image,
                scratch.layout,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                vk::PipelineStageFlags2::FRAGMENT_SHADER,
                vk::AccessFlags2::SHADER_SAMPLED_READ,
                false,
            ),
            image_barrier(
                gw.image,
                gw.layout,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                vk::PipelineStageFlags2::FRAGMENT_SHADER,
                vk::AccessFlags2::SHADER_SAMPLED_READ,
                false,
            ),
            external_srgb_premul_resolve_init_barrier(ext_image),
        ];
        let resolve_push = SrgbPremulResolvePush {
            nominal_backdrop_linear,
        };

        let color_attachment = vk::RenderingAttachmentInfo::default()
            .image_view(ext_view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::DONT_CARE)
            .store_op(vk::AttachmentStoreOp::STORE);
        let render_area = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: vk::Extent2D {
                width: w,
                height: h,
            },
        };
        let rendering_info = vk::RenderingInfo::default()
            .render_area(render_area)
            .layer_count(1)
            .color_attachments(core::slice::from_ref(&color_attachment));
        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: w as f32,
            height: h as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };

        // SAFETY: `scratch` 与 `ext_image` 均已转换至预期布局，`resolve_pipeline` 匹配 `ext_image` 格式。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&pre_resolve),
            );
            gpu.device.cmd_begin_rendering(cmd, &rendering_info);
            gpu.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, resolve_pipeline);
            gpu.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                pipelines.blur_layout,
                0,
                core::slice::from_ref(&desc_set),
                &[],
            );
            gpu.device.cmd_push_constants(
                cmd,
                pipelines.blur_layout,
                vk::ShaderStageFlags::COMPUTE
                    | vk::ShaderStageFlags::VERTEX
                    | vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(&resolve_push),
            );
            gpu.device
                .cmd_set_viewport(cmd, 0, core::slice::from_ref(&viewport));
            gpu.device
                .cmd_set_scissor(cmd, 0, core::slice::from_ref(&render_area));
            gpu.device.cmd_draw(cmd, 3, 1, 0, 0);
            gpu.device.cmd_end_rendering(cmd);

            if external_present {
                let to_present = [image_barrier(
                    ext_image,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::PRESENT_SRC_KHR,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    vk::PipelineStageFlags2::BOTTOM_OF_PIPE,
                    vk::AccessFlags2::NONE,
                    false,
                )];
                gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&to_present),
                );
            } else if external_shader_read_only {
                let to_read = [image_barrier(
                    ext_image,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    vk::PipelineStageFlags2::FRAGMENT_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                    false,
                )];
                gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&to_read),
                );
            }
        }
        scratch.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        gw.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        Ok(())
    }

    pub(crate) fn release_frame_pool_handles(&mut self) {
        for handle in self.blur.pending_releases.drain(..) {
            self.blur.pool.release(handle);
        }
    }

    pub(crate) fn enqueue_texture_blur(
        &mut self,
        source_slot: u32,
        source_uv_rect: [f32; 4],
        dst_slot: u32,
        plan: TextureBlurPlan,
        dst_newly_created: bool,
    ) {
        if let Some(existing) = self
            .pending_texture_blurs
            .iter_mut()
            .find(|item| item.dst_slot == dst_slot)
        {
            existing.source_slot = source_slot;
            existing.source_uv_rect = source_uv_rect;
            existing.plan = plan;
            existing.dst_newly_created |= dst_newly_created;
        } else {
            self.pending_texture_blurs.push(PendingTextureBlur {
                source_slot,
                source_uv_rect,
                dst_slot,
                plan,
                dst_newly_created,
            });
        }
    }

    #[must_use]
    pub(crate) fn has_pending_texture_blurs(&self) -> bool {
        !self.pending_texture_blurs.is_empty()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_pending_texture_blurs(
        &mut self,
        gpu: &Gpu,
        pipelines: &mut Pipelines,
        external_textures: &ExternalTextureManager,
        video: &VideoSurfaceManager,
        bc7_atlas: &Bc7AtlasManager,
        stats: &mut FrameStats,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        frame_index: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        let pending = core::mem::take(&mut self.pending_texture_blurs);
        if pending.is_empty() {
            return Ok(());
        }
        self.blur_idle_frames = 0;
        self.blur_idle_since = None;
        for item in pending {
            let Some(source_view) = external_textures
                .slot_view(item.source_slot)
                .or_else(|| {
                    video
                        .slot_view_and_size(item.source_slot)
                        .map(|(view, _, _)| view)
                })
                .or_else(|| {
                    bc7_atlas
                        .slot_view_and_size(item.source_slot)
                        .map(|(view, _, _)| view)
                })
            else {
                continue;
            };
            let Some((dst_image, dst_view)) = external_textures.slot_image_and_view(item.dst_slot)
            else {
                continue;
            };

            let half_desc = unbound_graph::TextureDesc::new(
                item.plan.half_size.0,
                item.plan.half_size.1,
                unbound_graph::TextureFormat::Rgba8,
            );
            let half = self.blur.pool.acquire(half_desc);
            let (half_view, half_image, half_new) =
                self.blur
                    .ensure(gpu, half.slot, half_desc, frame_index, frames_in_flight)?;

            let mut quarter_handle = None;
            let (quarter_view, quarter_image, quarter_new) = if let Some((qw, qh)) =
                item.plan.quarter_size
            {
                let quarter_desc =
                    unbound_graph::TextureDesc::new(qw, qh, unbound_graph::TextureFormat::Rgba8);
                let quarter = self.blur.pool.acquire(quarter_desc);
                quarter_handle = Some(quarter);
                self.blur.ensure(
                    gpu,
                    quarter.slot,
                    quarter_desc,
                    frame_index,
                    frames_in_flight,
                )?
            } else {
                (vk::ImageView::null(), vk::Image::null(), false)
            };

            if half_new {
                Self::transition_blur_image(gpu, cmd, half_image);
            }
            if quarter_new {
                Self::transition_blur_image(gpu, cmd, quarter_image);
            }
            if !half_new || (quarter_handle.is_some() && !quarter_new) {
                let pool_reuse = [vk::MemoryBarrier2::default()
                    .src_stage_mask(
                        vk::PipelineStageFlags2::FRAGMENT_SHADER
                            | vk::PipelineStageFlags2::COMPUTE_SHADER,
                    )
                    .src_access_mask(
                        vk::AccessFlags2::SHADER_SAMPLED_READ
                            | vk::AccessFlags2::SHADER_READ
                            | vk::AccessFlags2::SHADER_WRITE,
                    )
                    .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .dst_access_mask(
                        vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE,
                    )];
                // SAFETY: 向当前帧命令缓冲区录制池化模糊目标的跨帧同步屏障。
                unsafe {
                    gpu.device.cmd_pipeline_barrier2(
                        cmd,
                        &vk::DependencyInfo::default().memory_barriers(&pool_reuse),
                    );
                }
            }
            let (dst_old_layout, src_stage, src_access) = if item.dst_newly_created {
                (
                    vk::ImageLayout::UNDEFINED,
                    vk::PipelineStageFlags2::TOP_OF_PIPE,
                    vk::AccessFlags2::NONE,
                )
            } else {
                (
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::PipelineStageFlags2::FRAGMENT_SHADER
                        | vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                )
            };
            let to_general = [image_barrier(
                dst_image,
                dst_old_layout,
                vk::ImageLayout::GENERAL,
                src_stage,
                src_access,
                vk::PipelineStageFlags2::COMPUTE_SHADER,
                vk::AccessFlags2::SHADER_STORAGE_WRITE | vk::AccessFlags2::SHADER_SAMPLED_READ,
                false,
            )];
            // SAFETY: 向当前帧命令缓冲区录制目标图像布局转换屏障。
            unsafe {
                gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&to_general),
                );
            }

            let mut round_source_view = source_view;
            let mut round_source_layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
            let mut round = 0u32;
            for step in &item.plan.steps {
                let (pipeline, step_src_view, step_src_layout, step_dst_view) = match step.kind {
                    KawasePassKind::Downsample => {
                        if step.iteration == 0 {
                            (
                                pipelines.blur_down,
                                round_source_view,
                                round_source_layout,
                                half_view,
                            )
                        } else {
                            (
                                pipelines.blur_down,
                                half_view,
                                vk::ImageLayout::GENERAL,
                                quarter_view,
                            )
                        }
                    }
                    KawasePassKind::Upsample => {
                        if step.iteration == 1 {
                            (
                                pipelines.blur_up,
                                quarter_view,
                                vk::ImageLayout::GENERAL,
                                half_view,
                            )
                        } else {
                            (
                                pipelines.blur_up,
                                half_view,
                                vk::ImageLayout::GENERAL,
                                dst_view,
                            )
                        }
                    }
                };
                let step_uv_rect = if round == 0
                    && matches!(step.kind, KawasePassKind::Downsample)
                    && step.iteration == 0
                {
                    item.source_uv_rect
                } else {
                    TextureBlurSourceKey::FULL_UV_RECT
                };
                let ds_index = self.blur.set_cursor;
                self.blur.set_cursor += 1;
                self.blur_pass(
                    gpu,
                    pipelines,
                    stats,
                    cmd,
                    frame_slot,
                    frames_in_flight as usize,
                    ds_index,
                    pipeline,
                    step_src_view,
                    step_src_layout,
                    step_dst_view,
                    step.dst_size,
                    step.src_size,
                    step_uv_rect,
                    step.offset_radius,
                    step.iteration,
                )?;
                if matches!(step.kind, KawasePassKind::Upsample) && step.iteration == 0 {
                    round_source_view = dst_view;
                    round_source_layout = vk::ImageLayout::GENERAL;
                    round += 1;
                }
            }

            let to_read = [image_barrier(
                dst_image,
                vk::ImageLayout::GENERAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::PipelineStageFlags2::COMPUTE_SHADER,
                vk::AccessFlags2::SHADER_STORAGE_WRITE,
                vk::PipelineStageFlags2::FRAGMENT_SHADER,
                vk::AccessFlags2::SHADER_SAMPLED_READ,
                false,
            )];
            // SAFETY: 录制完成后将输出纹理转换回片元着色器只读采样布局。
            unsafe {
                gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&to_read),
                );
            }

            self.blur.pending_releases.push(half);
            if let Some(quarter) = quarter_handle {
                self.blur.pending_releases.push(quarter);
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_backdrop(
        &mut self,
        gpu: &Gpu,
        pipelines: &mut Pipelines,
        stats: &mut FrameStats,
        cmd: vk::CommandBuffer,
        backdrops: &[BackdropRequest],
        fallback_target: (u32, u32, vk::Image, vk::ImageView),
        internal_target_layout: Option<&mut vk::ImageLayout>,
        backdrop_pipelines: (vk::Pipeline, vk::Pipeline),
        frame_slot: usize,
        frame_index: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        if backdrops.is_empty() {
            return Ok(());
        }
        let Some((width, height, color_image, color_view)) =
            self.resolve_backdrop_target(fallback_target)
        else {
            return Ok(());
        };
        let plan = plan_all_backdrop_pyramids(backdrops, width, height);
        self.record_planned_tier_backdrops(
            gpu,
            pipelines,
            stats,
            cmd,
            backdrops,
            &plan,
            width,
            height,
            color_image,
            color_view,
            internal_target_layout,
            backdrop_pipelines,
            frame_slot,
            frame_index,
            frames_in_flight,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_backdrop_for_tier(
        &mut self,
        gpu: &Gpu,
        pipelines: &mut Pipelines,
        stats: &mut FrameStats,
        cmd: vk::CommandBuffer,
        backdrops: &[BackdropRequest],
        fallback_target: (u32, u32, vk::Image, vk::ImageView),
        internal_target_layout: Option<&mut vk::ImageLayout>,
        backdrop_pipelines: (vk::Pipeline, vk::Pipeline),
        frame_slot: usize,
        frame_index: u64,
        frames_in_flight: u32,
        tier_z: u16,
    ) -> Result<(), GpuError> {
        if backdrops.is_empty() {
            return Ok(());
        }
        let Some((width, height, color_image, color_view)) =
            self.resolve_backdrop_target(fallback_target)
        else {
            return Ok(());
        };
        let plan = plan_tier_backdrop_pyramids(backdrops, width, height, tier_z, false);
        self.record_planned_tier_backdrops(
            gpu,
            pipelines,
            stats,
            cmd,
            backdrops,
            &plan,
            width,
            height,
            color_image,
            color_view,
            internal_target_layout,
            backdrop_pipelines,
            frame_slot,
            frame_index,
            frames_in_flight,
        )
    }

    pub(crate) fn reap_retired(&mut self, gpu: &Gpu, completed_frame: u64) {
        self.blur.reap_retired(gpu, completed_frame);
        self.deferred_scratch_destroys
            .drain_ready_with(completed_frame, |scratch| {
                // SAFETY: 对应帧围栏已退役，中转附件不再被 GPU 引用。
                unsafe { scratch.destroy(gpu) };
            });
    }

    pub(crate) unsafe fn destroy_scratch(&mut self, gpu: &Gpu) {
        if let Some(scratch) = self.backdrop_scratch.take() {
            // SAFETY: 调用方保证设备已空闲。
            unsafe { scratch.destroy(gpu) };
        }
        self.deferred_scratch_destroys.drain_all_with(|scratch| {
            // SAFETY: 调用方保证设备已空闲。
            unsafe { scratch.destroy(gpu) };
        });
        self.scratch_idle_frames = 0;
        self.scratch_idle_since = None;
    }

    pub(crate) unsafe fn destroy_blur_targets(&mut self, gpu: &Gpu) {
        // SAFETY: 调用方保证设备已空闲。
        unsafe { self.blur.destroy(gpu) };
        self.blur_idle_frames = 0;
        self.blur_idle_since = None;
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Allocating or reusing BackdropScratch requires format, dimensions, glyph-weight toggle, and frame retirement parameters"
    )]
    fn ensure_backdrop_scratch(
        &mut self,
        gpu: &Gpu,
        format: vk::Format,
        width: u32,
        height: u32,
        needs_glyph_weight: bool,
        frame_index: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        let w = width.max(1);
        let h = height.max(1);
        if let Some(scratch) = &mut self.backdrop_scratch
            && scratch.format == format
            && scratch.width == w
            && scratch.height == h
        {
            if needs_glyph_weight && scratch.glyph_weight.is_none() {
                scratch.glyph_weight = Some(GlyphWeightAttachment::new(gpu, w, h)?);
            }
            return Ok(());
        }
        if let Some(old) = self.backdrop_scratch.take() {
            self.deferred_scratch_destroys
                .defer(frame_index, frames_in_flight, old);
        }
        self.backdrop_scratch = Some(BackdropScratch::new(gpu, format, w, h, needs_glyph_weight)?);
        Ok(())
    }

    fn resolve_backdrop_target(
        &self,
        fallback_target: (u32, u32, vk::Image, vk::ImageView),
    ) -> Option<(u32, u32, vk::Image, vk::ImageView)> {
        let (width, height, color_image, color_view) = if self.using_backdrop_scratch {
            let scratch = self.backdrop_scratch.as_ref()?;
            (scratch.width, scratch.height, scratch.image, scratch.view)
        } else {
            fallback_target
        };
        if width == 0 || height == 0 {
            return None;
        }
        Some((width, height, color_image, color_view))
    }

    #[allow(clippy::too_many_arguments)]
    fn record_planned_tier_backdrops(
        &mut self,
        gpu: &Gpu,
        pipelines: &mut Pipelines,
        stats: &mut FrameStats,
        cmd: vk::CommandBuffer,
        backdrops: &[BackdropRequest],
        plan: &TierBackdropPyramidPlan,
        width: u32,
        height: u32,
        color_image: vk::Image,
        color_view: vk::ImageView,
        mut internal_target_layout: Option<&mut vk::ImageLayout>,
        backdrop_pipelines: (vk::Pipeline, vk::Pipeline),
        frame_slot: usize,
        frame_index: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        if plan.is_empty() {
            return Ok(());
        }
        self.blur_idle_frames = 0;
        self.blur_idle_since = None;
        debug_assert!(
            !self.blur.graph.passes.is_empty(),
            "the backdrop render graph must compile"
        );

        let to_sample = [image_barrier(
            color_image,
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
            vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            vk::PipelineStageFlags2::COMPUTE_SHADER | vk::PipelineStageFlags2::FRAGMENT_SHADER,
            vk::AccessFlags2::SHADER_READ,
            false,
        )];
        // SAFETY: 向自有命令缓冲区录制命令。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_sample),
            );
        }
        if self.using_backdrop_scratch {
            if let Some(scratch) = &mut self.backdrop_scratch {
                scratch.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
            }
        } else if let Some(layout) = internal_target_layout.as_deref_mut() {
            *layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        }

        let mut group_descriptor_sets = Vec::with_capacity(plan.groups.len());
        for group in &plan.groups {
            let comp_ds = self.record_kawase_pyramid(
                gpu,
                pipelines,
                stats,
                cmd,
                group.key,
                width,
                height,
                color_view,
                frame_slot,
                frame_index,
                frames_in_flight,
            )?;
            group_descriptor_sets.push(comp_ds);
        }

        self.composite_tier_backdrops(
            gpu,
            pipelines,
            stats,
            cmd,
            backdrops,
            &plan.ordered_composites,
            &group_descriptor_sets,
            width,
            height,
            color_image,
            color_view,
            internal_target_layout,
            backdrop_pipelines,
        );

        self.last_frame_stats.tier_count = self.last_frame_stats.tier_count.saturating_add(1);
        self.last_frame_stats.kawase_pyramid_count = self
            .last_frame_stats
            .kawase_pyramid_count
            .saturating_add(plan.pyramid_count() as u32);
        self.last_frame_stats.composite_count = self
            .last_frame_stats
            .composite_count
            .saturating_add(plan.composite_count() as u32);

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn record_kawase_pyramid(
        &mut self,
        gpu: &Gpu,
        pipelines: &mut Pipelines,
        stats: &mut FrameStats,
        cmd: vk::CommandBuffer,
        key: BackdropBlurPyramidKey,
        width: u32,
        height: u32,
        color_view: vk::ImageView,
        frame_slot: usize,
        frame_index: u64,
        frames_in_flight: u32,
    ) -> Result<vk::DescriptorSet, GpuError> {
        use unbound_graph::TextureFormat;

        let levels = key.levels.max(1);
        let offset = key.offset();

        let blur_vk_format = select_backdrop_blur_format();
        let (down_pipeline, up_pipeline) =
            (pipelines.backdrop_blur_down, pipelines.backdrop_blur_up);
        let alloc_dims = backdrop_blur_pyramid_level_dimensions(width, height, levels);
        let mut mip_handles = Vec::with_capacity(levels);
        let mut mip_views = Vec::with_capacity(levels);
        let mut mip_sizes = Vec::with_capacity(levels);
        let mut mip_alloc_sizes = Vec::with_capacity(levels);
        for (lvl, (alloc_mw, alloc_mh)) in alloc_dims.into_iter().enumerate() {
            let shift = (lvl + 1) as u32;
            let mw = (width >> shift).max(1);
            let mh = (height >> shift).max(1);
            let desc = unbound_graph::TextureDesc::new(alloc_mw, alloc_mh, TextureFormat::Rgba8);
            let handle = self.blur.pool.acquire(desc);
            let (view, image, is_new) = self.blur.ensure_with_format(
                gpu,
                handle.slot,
                desc,
                blur_vk_format,
                frame_index,
                frames_in_flight,
            )?;
            if is_new {
                Self::transition_blur_image(gpu, cmd, image);
            }
            mip_handles.push(handle);
            mip_views.push(view);
            mip_sizes.push((mw, mh));
            mip_alloc_sizes.push((alloc_mw, alloc_mh));
        }

        let scene_size = (width, height);
        let frame_count = frames_in_flight as usize;

        let mut src_view = color_view;
        let mut src_layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        let mut src_size = scene_size;
        let mut src_uv_rect = [0.0, 0.0, 1.0, 1.0];
        for lvl in 0..levels {
            let set_idx = self.blur.set_cursor;
            self.blur.set_cursor += 1;
            self.blur_pass(
                gpu,
                pipelines,
                stats,
                cmd,
                frame_slot,
                frame_count,
                set_idx,
                down_pipeline,
                src_view,
                src_layout,
                mip_views[lvl],
                mip_sizes[lvl],
                src_size,
                src_uv_rect,
                offset,
                lvl as u32,
            )?;
            src_view = mip_views[lvl];
            src_layout = vk::ImageLayout::GENERAL;
            src_size = mip_sizes[lvl];
            src_uv_rect = blur_uv_rect(mip_sizes[lvl], mip_alloc_sizes[lvl]);
        }

        for lvl in (1..levels).rev() {
            let (dst_view, dst_size) = (mip_views[lvl - 1], mip_sizes[lvl - 1]);
            let set_idx = self.blur.set_cursor;
            self.blur.set_cursor += 1;
            self.blur_pass(
                gpu,
                pipelines,
                stats,
                cmd,
                frame_slot,
                frame_count,
                set_idx,
                up_pipeline,
                mip_views[lvl],
                vk::ImageLayout::GENERAL,
                dst_view,
                dst_size,
                mip_sizes[lvl],
                blur_uv_rect(mip_sizes[lvl], mip_alloc_sizes[lvl]),
                offset,
                lvl as u32,
            )?;
        }

        let output_view = mip_views[0];
        let comp_set = self.blur.set_cursor;
        self.blur.set_cursor += 1;
        let comp_ds = self.bind_blur_binding(
            gpu,
            pipelines,
            frame_slot,
            frame_count,
            comp_set,
            output_view,
            vk::ImageLayout::GENERAL,
            output_view,
        )?;

        for handle in mip_handles {
            self.blur.pending_releases.push(handle);
        }
        Ok(comp_ds)
    }

    fn transition_blur_image(gpu: &Gpu, cmd: vk::CommandBuffer, image: vk::Image) {
        let ready = [image_barrier(
            image,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::GENERAL,
            vk::PipelineStageFlags2::TOP_OF_PIPE,
            vk::AccessFlags2::NONE,
            vk::PipelineStageFlags2::COMPUTE_SHADER,
            vk::AccessFlags2::SHADER_WRITE,
            false,
        )];
        // SAFETY: 向自有命令缓冲区录制命令。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&ready),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn bind_blur_binding(
        &mut self,
        gpu: &Gpu,
        pipelines: &mut Pipelines,
        frame_slot: usize,
        frame_count: usize,
        set_index: usize,
        source_view: vk::ImageView,
        source_layout: vk::ImageLayout,
        dest_view: vk::ImageView,
    ) -> Result<vk::DescriptorSet, GpuError> {
        let slot = frame_slot % frame_count.max(1);
        let ds = pipelines.ensure_blur_set(gpu, slot, set_index)?;
        // SAFETY: 录制前渲染器已等待该帧槽位退役，且同帧内按单调游标独占 `set_index`。
        unsafe {
            pipelines.update_blur_set(gpu, slot, set_index, source_view, source_layout, dest_view);
        }
        Ok(ds)
    }

    #[allow(clippy::too_many_arguments)]
    fn blur_pass(
        &mut self,
        gpu: &Gpu,
        pipelines: &mut Pipelines,
        stats: &mut FrameStats,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        frame_count: usize,
        set_index: usize,
        pipeline: vk::Pipeline,
        source_view: vk::ImageView,
        source_layout: vk::ImageLayout,
        dest_view: vk::ImageView,
        dest_size: (u32, u32),
        _source_size: (u32, u32),
        source_uv_rect: [f32; 4],
        radius: f32,
        iteration: u32,
    ) -> Result<(), GpuError> {
        let ds = self.bind_blur_binding(
            gpu,
            pipelines,
            frame_slot,
            frame_count,
            set_index,
            source_view,
            source_layout,
            dest_view,
        )?;

        let push = BlurPush {
            uv_rect: source_uv_rect,
            dst_size: [dest_size.0 as f32, dest_size.1 as f32],
            radius,
            iteration,
        };
        // SAFETY: 命令缓冲区处于录制状态；管线、布局与描述符集均归本渲染器所有。
        unsafe {
            let device = &gpu.device;
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, pipeline);
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                pipelines.blur_layout,
                0,
                &[ds],
                &[],
            );
            device.cmd_push_constants(
                cmd,
                pipelines.blur_layout,
                vk::ShaderStageFlags::COMPUTE
                    | vk::ShaderStageFlags::VERTEX
                    | vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(&push),
            );
            device.cmd_dispatch(
                cmd,
                dest_size.0.div_ceil(8).max(1),
                dest_size.1.div_ceil(8).max(1),
                1,
            );
        }
        stats.compute_dispatches += 1;

        let visible = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
            .dst_stage_mask(
                vk::PipelineStageFlags2::COMPUTE_SHADER | vk::PipelineStageFlags2::FRAGMENT_SHADER,
            )
            .dst_access_mask(vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE)];
        // SAFETY: 向自有命令缓冲区录制命令。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().memory_barriers(&visible),
            );
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn composite_tier_backdrops(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        stats: &mut FrameStats,
        cmd: vk::CommandBuffer,
        backdrops: &[BackdropRequest],
        ordered_composites: &[(usize, usize)],
        group_descriptor_sets: &[vk::DescriptorSet],
        width: u32,
        height: u32,
        color_image: vk::Image,
        color_view: vk::ImageView,
        internal_target_layout: Option<&mut vk::ImageLayout>,
        backdrop_pipelines: (vk::Pipeline, vk::Pipeline),
    ) {
        let (backdrop_erase_pipeline, backdrop_composite_pipeline) = backdrop_pipelines;
        let to_attachment = [image_barrier(
            color_image,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            vk::PipelineStageFlags2::COMPUTE_SHADER | vk::PipelineStageFlags2::FRAGMENT_SHADER,
            vk::AccessFlags2::SHADER_READ,
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
            vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            false,
        )];
        // SAFETY: 处于录制状态且目标图像由本帧独占。
        unsafe {
            let device = &gpu.device;
            device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_attachment),
            );
            let gw_info = self.active_glyph_weight_info();
            if let Some((gw_image, _, gw_layout)) = gw_info {
                let gw_barrier = [image_barrier(
                    gw_image,
                    gw_layout,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_READ
                        | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    false,
                )];
                device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&gw_barrier),
                );
            }
            let primary_attachment = vk::RenderingAttachmentInfo::default()
                .image_view(color_view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::STORE);
            let color_attachments = [
                primary_attachment,
                vk::RenderingAttachmentInfo::default()
                    .image_view(gw_info.map_or(vk::ImageView::null(), |(_, view, _)| view))
                    .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::LOAD)
                    .store_op(vk::AttachmentStoreOp::STORE),
            ];
            let attachment_count = if gw_info.is_some() { 2 } else { 1 };
            let area = vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: vk::Extent2D { width, height },
            };
            device.cmd_begin_rendering(
                cmd,
                &vk::RenderingInfo::default()
                    .render_area(area)
                    .layer_count(1)
                    .color_attachments(&color_attachments[..attachment_count]),
            );
            let viewport = vk::Viewport {
                x: 0.0,
                y: 0.0,
                width: width as f32,
                height: height as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };
            device.cmd_set_viewport(cmd, 0, &[viewport]);
            device.cmd_set_scissor(cmd, 0, &[area]);

            let mut bound_group: Option<usize> = None;
            for &(req_idx, group_idx) in ordered_composites {
                let (Some(request), Some(&descriptor_set)) =
                    (backdrops.get(req_idx), group_descriptor_sets.get(group_idx))
                else {
                    continue;
                };
                if bound_group != Some(group_idx) {
                    device.cmd_bind_descriptor_sets(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        pipelines.blur_layout,
                        0,
                        &[descriptor_set],
                        &[],
                    );
                    bound_group = Some(group_idx);
                }
                let corner_n = if request.corner_n.is_finite() && request.corner_n > 0.0 {
                    unbound_math::corner::canonicalize_corner_n(request.corner_n)
                } else {
                    unbound_math::corner::CORNER_N_ROUND
                };
                let fade_opacity = if request.fade_opacity.is_finite() {
                    request.fade_opacity.clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let push = BackdropCompositePush {
                    rect: request.rect,
                    radii: request.corner_radii,
                    tint_color: request.tint_color,
                    params: [
                        request.luminosity_opacity,
                        request.noise_opacity,
                        request.saturation,
                        corner_n,
                    ],
                    extra: [fade_opacity, width as f32, height as f32, 0.0],
                };
                device.cmd_push_constants(
                    cmd,
                    pipelines.blur_layout,
                    vk::ShaderStageFlags::COMPUTE
                        | vk::ShaderStageFlags::VERTEX
                        | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&push),
                );
                device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    backdrop_erase_pipeline,
                );
                device.cmd_draw(cmd, 3, 1, 0, 0);
                device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    backdrop_composite_pipeline,
                );
                device.cmd_draw(cmd, 3, 1, 0, 0);
                stats.draw_calls += 2;
                stats.recorded_draw_calls += 2;
            }
            device.cmd_end_rendering(cmd);
        }
        if self.using_backdrop_scratch {
            if let Some(scratch) = &mut self.backdrop_scratch {
                scratch.layout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
                if self.using_glyph_weight
                    && let Some(gw) = &mut scratch.glyph_weight
                {
                    gw.layout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
                }
            }
        } else if let Some(layout) = internal_target_layout {
            *layout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlurTargetInfo {
    pub slot: usize,
    pub width: u32,
    pub height: u32,
    pub format: vk::Format,
    pub allocation_bytes: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct BackdropScratchInfo {
    pub width: u32,
    pub height: u32,
    pub format: vk::Format,
    pub allocation_bytes: u64,
    pub active_this_frame: bool,
}

pub(crate) fn external_scratch_copy_init_barrier(
    ext_image: vk::Image,
) -> vk::ImageMemoryBarrier2<'static> {
    image_barrier(
        ext_image,
        vk::ImageLayout::UNDEFINED,
        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
        vk::PipelineStageFlags2::TRANSFER,
        vk::AccessFlags2::NONE,
        vk::PipelineStageFlags2::TRANSFER,
        vk::AccessFlags2::TRANSFER_WRITE,
        false,
    )
}

pub(crate) fn external_srgb_premul_resolve_init_barrier(
    ext_image: vk::Image,
) -> vk::ImageMemoryBarrier2<'static> {
    image_barrier(
        ext_image,
        vk::ImageLayout::UNDEFINED,
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
        vk::AccessFlags2::NONE,
        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
        vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        BackdropBlurPipeline, BackdropBlurPyramidKey, BackdropBlurStats, BackdropRequest,
        BlurTargets, MAX_BACKDROP_TIERS, backdrop_blur_plan, backdrop_overlay_split_tiers,
        backdrop_overlay_split_z, blur_bucket_dim, blur_uv_rect,
        capped_blur_output_extent_with_limit, external_scratch_copy_init_barrier,
        external_srgb_premul_resolve_init_barrier, plan_frame_backdrop_stats,
        plan_tier_backdrop_pyramids,
    };
    use crate::texture_blur::{TextureBlurParams, TextureBlurPlan};

    #[test]
    fn backdrop_overlay_split_z_picks_lowest_positive_overlay_threshold() {
        assert_eq!(backdrop_overlay_split_z(&[]), None);
        let zero_only = [BackdropRequest::default()];
        assert_eq!(backdrop_overlay_split_z(&zero_only), None);

        let mixed = [
            BackdropRequest {
                split_z: 1132,
                ..Default::default()
            },
            BackdropRequest {
                split_z: 0,
                ..Default::default()
            },
            BackdropRequest {
                split_z: 1100,
                ..Default::default()
            },
        ];
        assert_eq!(backdrop_overlay_split_z(&mixed), Some(1100));
    }

    #[test]
    fn backdrop_overlay_split_tiers_deduplicates_sorts_and_caps_at_four() {
        let reqs = [
            BackdropRequest {
                split_z: 1200,
                ..Default::default()
            },
            BackdropRequest {
                split_z: 0,
                ..Default::default()
            },
            BackdropRequest {
                split_z: 900,
                ..Default::default()
            },
            BackdropRequest {
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                split_z: 900,
                ..Default::default()
            },
            BackdropRequest {
                split_z: 1300,
                ..Default::default()
            },
            BackdropRequest {
                split_z: 1400,
                ..Default::default()
            },
        ];
        let (tiers, count) = backdrop_overlay_split_tiers(&reqs);
        assert_eq!(count, MAX_BACKDROP_TIERS);
        assert_eq!(tiers, [900, 1100, 1200, 1300]);
    }

    #[test]
    fn backdrop_blur_plan_scales_levels_and_keeps_offsets_alias_free() {
        assert_eq!(backdrop_blur_plan(0.0, 1920, 1080), (0, 0.0));
        assert_eq!(backdrop_blur_plan(-1.0, 1920, 1080), (0, 0.0));
        assert_eq!(backdrop_blur_plan(f32::NAN, 1920, 1080), (0, 0.0));
        assert_eq!(backdrop_blur_plan(f32::INFINITY, 1920, 1080), (0, 0.0));
        assert_eq!(backdrop_blur_plan(f32::NEG_INFINITY, 1920, 1080), (0, 0.0));
        assert_eq!(backdrop_blur_plan(12.0, 0, 1080), (0, 0.0));
        assert_eq!(backdrop_blur_plan(12.0, 1920, 0), (0, 0.0));

        let (lvl20, off20) = backdrop_blur_plan(20.0, 1920, 1080);
        assert_eq!(lvl20, 4);
        assert!((0.5..=1.75).contains(&off20));

        let (lvl30, off30) = backdrop_blur_plan(30.0, 1920, 1080);
        assert_eq!(lvl30, 5);
        assert!((0.5..=1.75).contains(&off30));

        let (lvl_tiny, off_tiny) = backdrop_blur_plan(20.0, 8, 8);
        assert_eq!(lvl_tiny, 2);
        assert!((0.5..=1.75).contains(&off_tiny));
    }

    #[test]
    fn plan_tier_backdrop_pyramids_skips_zero_negative_and_non_finite_radius() {
        let req = |x: f32, radius: f32| BackdropRequest {
            rect: [x, 0.0, 200.0, 120.0],
            radius,
            ..BackdropRequest::default()
        };
        let zero_cost = [
            req(0.0, 0.0),
            req(20.0, -4.0),
            req(40.0, f32::NAN),
            req(60.0, f32::INFINITY),
        ];
        let empty_plan = plan_tier_backdrop_pyramids(&zero_cost, 1920, 1080, 0, false);
        assert!(empty_plan.is_empty());
        assert_eq!(empty_plan.groups.len(), 0);
        assert_eq!(empty_plan.ordered_composites.len(), 0);

        let empty_stats = plan_frame_backdrop_stats(&zero_cost, 1920, 1080);
        assert_eq!(empty_stats.kawase_pyramid_count, 0);
        assert_eq!(empty_stats.composite_count, 0);

        let mixed = [
            req(0.0, 0.0),
            req(10.0, 18.0),
            req(20.0, -1.0),
            req(30.0, f32::NAN),
        ];
        let mixed_plan = plan_tier_backdrop_pyramids(&mixed, 1920, 1080, 0, false);
        assert_eq!(mixed_plan.groups.len(), 1);
        assert_eq!(mixed_plan.ordered_composites, vec![(1, 0)]);

        let mixed_stats = plan_frame_backdrop_stats(&mixed, 1920, 1080);
        assert_eq!(mixed_stats.kawase_pyramid_count, 1);
        assert_eq!(mixed_stats.composite_count, 1);
    }

    #[test]
    fn capped_blur_output_extent_preserves_aspect_ratio_and_caps_long_edge() {
        use crate::texture_blur::BlurQualityTier;
        let limit = BlurQualityTier::Low.max_output_extent();
        assert_eq!(
            capped_blur_output_extent_with_limit(3840, 2160, limit),
            (512, 288)
        );
        assert_eq!(
            capped_blur_output_extent_with_limit(2160, 3840, limit),
            (288, 512)
        );
        assert_eq!(
            capped_blur_output_extent_with_limit(7680, 4320, limit),
            (512, 288)
        );
        assert_eq!(
            capped_blur_output_extent_with_limit(400, 300, limit),
            (400, 300)
        );
        assert_eq!(
            capped_blur_output_extent_with_limit(512, 512, limit),
            (512, 512)
        );
        assert_eq!(capped_blur_output_extent_with_limit(0, 0, limit), (1, 1));
    }

    #[test]
    fn capped_blur_output_extent_respects_all_quality_tier_limits_without_upscaling() {
        use crate::texture_blur::BlurQualityTier;

        assert_eq!(
            capped_blur_output_extent_with_limit(
                3840,
                2160,
                BlurQualityTier::UltraLow.max_output_extent()
            ),
            (256, 144)
        );
        assert_eq!(
            capped_blur_output_extent_with_limit(
                3840,
                2160,
                BlurQualityTier::Low.max_output_extent()
            ),
            (512, 288)
        );
        assert_eq!(
            capped_blur_output_extent_with_limit(
                3840,
                2160,
                BlurQualityTier::Medium.max_output_extent()
            ),
            (1024, 576)
        );
        assert_eq!(
            capped_blur_output_extent_with_limit(
                3840,
                2160,
                BlurQualityTier::High.max_output_extent()
            ),
            (1920, 1080)
        );
        assert_eq!(
            capped_blur_output_extent_with_limit(
                2160,
                3840,
                BlurQualityTier::High.max_output_extent()
            ),
            (1080, 1920)
        );
        assert_eq!(
            capped_blur_output_extent_with_limit(
                1280,
                720,
                BlurQualityTier::High.max_output_extent()
            ),
            (1280, 720)
        );
        assert_eq!(
            capped_blur_output_extent_with_limit(
                1920,
                1080,
                BlurQualityTier::High.max_output_extent()
            ),
            (1920, 1080)
        );
        assert_eq!(capped_blur_output_extent_with_limit(0, 0, 0), (1, 1));
    }

    #[test]
    fn blur_bucket_alignment_and_uv_rect_are_consistent() {
        assert_eq!(blur_bucket_dim(0), 256);
        assert_eq!(blur_bucket_dim(1), 256);
        assert_eq!(blur_bucket_dim(256), 256);
        assert_eq!(blur_bucket_dim(257), 512);
        assert_eq!(blur_bucket_dim(1100), 1280);
        assert_eq!(blur_bucket_dim(1280), 1280);

        let uv = blur_uv_rect((640, 360), (1280, 512));
        assert_eq!(uv[0], 0.0);
        assert_eq!(uv[1], 0.0);
        assert!((uv[2] - 0.5).abs() < 1e-6);
        assert!((uv[3] - (360.0 / 512.0)).abs() < 1e-6);
    }

    #[test]
    fn blur_targets_compile_graph_succeeds_with_three_passes() {
        let graph = BlurTargets::compile_graph();
        assert_eq!(graph.passes.len(), 3);
        assert!(!graph.lifetimes.is_empty());
    }

    #[test]
    fn pending_texture_blur_coalesces_by_destination_slot() {
        use crate::texture_blur::TextureBlurSourceKey;

        let mut pipeline = BackdropBlurPipeline::new();
        assert_eq!(pipeline.pool_creation_count(), 0);
        assert!(!pipeline.is_using_scratch());

        let plan_a = TextureBlurPlan::compute(256, 256, TextureBlurParams::new(8.0));
        let plan_b = TextureBlurPlan::compute(256, 256, TextureBlurParams::new(16.0));
        let plan_c = TextureBlurPlan::compute(128, 128, TextureBlurParams::new(6.0));

        let sub_uv = [0.25, 0.5, 0.5, 0.25];
        pipeline.enqueue_texture_blur(50, TextureBlurSourceKey::FULL_UV_RECT, 60, plan_a, true);
        pipeline.enqueue_texture_blur(51, sub_uv, 60, plan_b.clone(), false);
        pipeline.enqueue_texture_blur(52, TextureBlurSourceKey::FULL_UV_RECT, 61, plan_c, false);

        assert_eq!(pipeline.pending_texture_blurs.len(), 2);
        let merged = &pipeline.pending_texture_blurs[0];
        assert_eq!(merged.dst_slot, 60);
        assert_eq!(merged.source_slot, 51);
        assert_eq!(merged.source_uv_rect, sub_uv);
        assert_eq!(merged.plan.steps.len(), plan_b.steps.len());
        assert!(merged.dst_newly_created);

        let second = &pipeline.pending_texture_blurs[1];
        assert_eq!(second.dst_slot, 61);
        assert_eq!(second.source_slot, 52);
        assert_eq!(second.source_uv_rect, TextureBlurSourceKey::FULL_UV_RECT);
        assert!(!second.dst_newly_created);
    }

    #[test]
    fn plan_tier_backdrop_pyramids_reuses_single_pyramid_for_four_same_radius_requests() {
        let reqs: Vec<BackdropRequest> = (0..4)
            .map(|i| BackdropRequest {
                rect: [i as f32 * 120.0, 24.0, 100.0, 80.0],
                radius: 20.0,
                split_z: 1100,
                ..Default::default()
            })
            .collect();

        let plan = plan_tier_backdrop_pyramids(&reqs, 1920, 1080, 1100, false);
        assert_eq!(plan.pyramid_count(), 1);
        assert_eq!(plan.composite_count(), 4);
        assert_eq!(plan.groups[0].request_indices, vec![0, 1, 2, 3]);
        assert_eq!(
            plan.ordered_composites,
            vec![(0, 0), (1, 0), (2, 0), (3, 0)]
        );

        let frame_stats = plan_frame_backdrop_stats(&reqs, 1920, 1080);
        assert_eq!(
            frame_stats,
            BackdropBlurStats {
                tier_count: 1,
                kawase_pyramid_count: 1,
                composite_count: 4,
            }
        );
    }

    #[test]
    fn plan_tier_backdrop_pyramids_splits_distinct_radii_and_preserves_composite_order() {
        let reqs = [
            BackdropRequest {
                rect: [0.0, 0.0, 100.0, 80.0],
                radius: 20.0,
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                rect: [120.0, 0.0, 100.0, 80.0],
                radius: 30.0,
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                rect: [240.0, 0.0, 100.0, 80.0],
                radius: 20.0,
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                rect: [360.0, 0.0, 100.0, 80.0],
                radius: 30.0,
                split_z: 1100,
                ..Default::default()
            },
        ];

        let plan = plan_tier_backdrop_pyramids(&reqs, 1920, 1080, 1100, false);
        assert_eq!(plan.pyramid_count(), 2);
        assert_eq!(plan.composite_count(), 4);

        let (lvl20, off20) = backdrop_blur_plan(20.0, 1920, 1080);
        let (lvl30, off30) = backdrop_blur_plan(30.0, 1920, 1080);
        assert_eq!(
            plan.groups[0].key,
            BackdropBlurPyramidKey::from_plan(lvl20, off20)
        );
        assert_eq!(plan.groups[0].request_indices, vec![0, 2]);
        assert_eq!(
            plan.groups[1].key,
            BackdropBlurPyramidKey::from_plan(lvl30, off30)
        );
        assert_eq!(plan.groups[1].request_indices, vec![1, 3]);
        assert_eq!(
            plan.ordered_composites,
            vec![(0, 0), (1, 1), (2, 0), (3, 1)]
        );

        let frame_stats = plan_frame_backdrop_stats(&reqs, 1920, 1080);
        assert_eq!(
            frame_stats,
            BackdropBlurStats {
                tier_count: 1,
                kawase_pyramid_count: 2,
                composite_count: 4,
            }
        );
    }

    #[test]
    fn plan_tier_backdrop_pyramids_keeps_distinct_tiers_independent_and_handles_overflow() {
        let two_tiers = [
            BackdropRequest {
                radius: 20.0,
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                radius: 20.0,
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                radius: 20.0,
                split_z: 1200,
                ..Default::default()
            },
            BackdropRequest {
                radius: 20.0,
                split_z: 1200,
                ..Default::default()
            },
        ];
        let plan_a = plan_tier_backdrop_pyramids(&two_tiers, 1920, 1080, 1100, false);
        let plan_b = plan_tier_backdrop_pyramids(&two_tiers, 1920, 1080, 1200, false);
        assert_eq!(plan_a.pyramid_count(), 1);
        assert_eq!(plan_a.composite_count(), 2);
        assert_eq!(plan_b.pyramid_count(), 1);
        assert_eq!(plan_b.composite_count(), 2);

        let frame_stats = plan_frame_backdrop_stats(&two_tiers, 1920, 1080);
        assert_eq!(
            frame_stats,
            BackdropBlurStats {
                tier_count: 2,
                kawase_pyramid_count: 2,
                composite_count: 4,
            }
        );

        let overflow_tiers = [
            BackdropRequest {
                radius: 20.0,
                split_z: 1000,
                ..Default::default()
            },
            BackdropRequest {
                radius: 20.0,
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                radius: 20.0,
                split_z: 1200,
                ..Default::default()
            },
            BackdropRequest {
                radius: 20.0,
                split_z: 1300,
                ..Default::default()
            },
            BackdropRequest {
                radius: 20.0,
                split_z: 1400,
                ..Default::default()
            },
            BackdropRequest {
                radius: 20.0,
                split_z: 1500,
                ..Default::default()
            },
        ];
        let last_tier_plan = plan_tier_backdrop_pyramids(&overflow_tiers, 1920, 1080, 1300, true);
        assert_eq!(last_tier_plan.pyramid_count(), 1);
        assert_eq!(last_tier_plan.composite_count(), 1);
        assert_eq!(last_tier_plan.groups[0].request_indices, vec![3]);

        let overflow_stats = plan_frame_backdrop_stats(&overflow_tiers, 1920, 1080);
        assert_eq!(
            overflow_stats,
            BackdropBlurStats {
                tier_count: MAX_BACKDROP_TIERS as u32,
                kawase_pyramid_count: MAX_BACKDROP_TIERS as u32,
                composite_count: MAX_BACKDROP_TIERS as u32,
            }
        );
    }

    #[test]
    fn plan_tier_backdrop_pyramids_handles_empty_requests_and_zero_extent() {
        let empty: [BackdropRequest; 0] = [];
        let plan = plan_tier_backdrop_pyramids(&empty, 1920, 1080, 1100, false);
        assert!(plan.is_empty());
        assert_eq!(plan.pyramid_count(), 0);
        assert_eq!(plan.composite_count(), 0);
        assert_eq!(
            plan_frame_backdrop_stats(&empty, 1920, 1080),
            BackdropBlurStats::default()
        );

        let single = [BackdropRequest {
            radius: 20.0,
            split_z: 1100,
            ..Default::default()
        }];
        assert!(plan_tier_backdrop_pyramids(&single, 0, 1080, 1100, false).is_empty());
        assert!(plan_tier_backdrop_pyramids(&single, 1920, 0, 1100, false).is_empty());
        assert_eq!(
            plan_frame_backdrop_stats(&single, 0, 1080),
            BackdropBlurStats::default()
        );

        let pipeline = BackdropBlurPipeline::new();
        assert_eq!(pipeline.last_frame_stats(), BackdropBlurStats::default());
        assert_eq!(pipeline.last_frame_kawase_pyramid_count(), 0);
    }
    #[test]
    fn backdrop_request_fade_opacity_defaults_to_one_and_clamps() {
        let default_req = BackdropRequest::default();
        assert!((default_req.fade_opacity - 1.0).abs() < 1e-6);

        let half = default_req.with_opacity(0.45);
        assert!((half.fade_opacity - 0.45).abs() < 1e-6);

        assert_eq!(default_req.with_opacity(-0.5).fade_opacity, 0.0);
        assert_eq!(default_req.with_opacity(1.8).fade_opacity, 1.0);
        assert_eq!(default_req.with_opacity(f32::NAN).fade_opacity, 1.0);
        assert_eq!(default_req.with_opacity(f32::INFINITY).fade_opacity, 1.0);
    }

    #[test]
    fn backdrop_blur_idle_reclaim_releases_targets_and_scratch_after_n_frames() {
        use ash::vk;

        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };

        let mut pipeline = BackdropBlurPipeline::new();
        assert_eq!(
            pipeline.idle_reclaim_frames(),
            super::DEFAULT_BLUR_IDLE_RECLAIM_FRAMES
        );
        assert_eq!(pipeline.vram_bytes(), 0);

        const IDLE_LIMIT: u32 = 3;
        const FRAMES_IN_FLIGHT: u32 = 2;
        pipeline.set_idle_reclaim_frames(IDLE_LIMIT);

        let ext_color = Some((vk::Image::null(), vk::ImageView::null(), 320, 180));
        let ext_format = vk::Format::R8G8B8A8_UNORM;

        pipeline
            .begin_frame(
                &gpu,
                ext_color,
                ext_format,
                true,
                true,
                false,
                1,
                FRAMES_IN_FLIGHT,
            )
            .expect("active frame begin");
        assert!(pipeline.is_using_scratch());
        let half_desc =
            unbound_graph::TextureDesc::new(256, 256, unbound_graph::TextureFormat::Rgba16f);
        let full_desc =
            unbound_graph::TextureDesc::new(512, 256, unbound_graph::TextureFormat::Rgba16f);
        let half = pipeline.blur.pool.acquire(half_desc);
        pipeline
            .blur
            .ensure(&gpu, half.slot, half_desc, 1, FRAMES_IN_FLIGHT)
            .expect("ensure half blur target");
        let full = pipeline.blur.pool.acquire(full_desc);
        pipeline
            .blur
            .ensure(&gpu, full.slot, full_desc, 1, FRAMES_IN_FLIGHT)
            .expect("ensure full blur target");
        pipeline.blur.pending_releases.push(half);
        pipeline.blur.pending_releases.push(full);
        pipeline.release_frame_pool_handles();

        let active_vram = pipeline.vram_bytes();
        assert!(active_vram > 0);
        let (targets, scratch, deferred) = pipeline.inventory();
        assert_eq!(targets.len(), 2);
        assert!(scratch.is_some());
        assert_eq!(deferred, 0);
        let creations_before_reclaim = pipeline.pool_creation_count();
        assert_eq!(creations_before_reclaim, 2);

        for frame in 2..=3u64 {
            pipeline
                .begin_frame(
                    &gpu,
                    ext_color,
                    ext_format,
                    false,
                    false,
                    false,
                    frame,
                    FRAMES_IN_FLIGHT,
                )
                .expect("idle frame before threshold");
            assert!(!pipeline.is_using_scratch());
            assert_eq!(pipeline.vram_bytes(), active_vram);
        }
        assert_eq!(pipeline.blur_idle_frames(), 2);
        assert_eq!(pipeline.scratch_idle_frames(), 2);

        pipeline
            .begin_frame(
                &gpu,
                ext_color,
                ext_format,
                true,
                true,
                false,
                4,
                FRAMES_IN_FLIGHT,
            )
            .expect("reactivated frame");
        assert_eq!(pipeline.blur_idle_frames(), 0);
        assert_eq!(pipeline.scratch_idle_frames(), 0);
        assert_eq!(pipeline.vram_bytes(), active_vram);

        pipeline
            .begin_frame(
                &gpu,
                ext_color,
                ext_format,
                false,
                false,
                false,
                5,
                FRAMES_IN_FLIGHT,
            )
            .expect("idle frame 1");
        pipeline
            .begin_frame(
                &gpu,
                ext_color,
                ext_format,
                false,
                false,
                false,
                6,
                FRAMES_IN_FLIGHT,
            )
            .expect("idle frame 2");
        assert_eq!(pipeline.blur_idle_frames(), 2);
        assert_eq!(pipeline.scratch_idle_frames(), 2);
        assert_eq!(pipeline.inventory().2, 0);

        pipeline
            .begin_frame(
                &gpu,
                ext_color,
                ext_format,
                false,
                false,
                false,
                7,
                FRAMES_IN_FLIGHT,
            )
            .expect("idle frame 3 triggers deferred reclaim");
        let (targets_after, scratch_after, deferred_after) = pipeline.inventory();
        assert!(targets_after.is_empty());
        assert!(scratch_after.is_none());
        assert_eq!(deferred_after, active_vram);
        assert_eq!(pipeline.blur_idle_frames(), 0);
        assert_eq!(pipeline.scratch_idle_frames(), 0);

        pipeline.reap_retired(&gpu, 8);
        assert_eq!(pipeline.vram_bytes(), active_vram);

        pipeline.reap_retired(&gpu, 9);
        assert_eq!(pipeline.vram_bytes(), 0);
        assert_eq!(pipeline.inventory().2, 0);

        pipeline
            .begin_frame(
                &gpu,
                ext_color,
                ext_format,
                true,
                true,
                false,
                10,
                FRAMES_IN_FLIGHT,
            )
            .expect("reopen after reclaim");
        let reopened = pipeline.blur.pool.acquire(half_desc);
        pipeline
            .blur
            .ensure(&gpu, reopened.slot, half_desc, 10, FRAMES_IN_FLIGHT)
            .expect("reallocate blur target after reclaim");
        pipeline.blur.pending_releases.push(reopened);
        pipeline.release_frame_pool_handles();
        assert!(pipeline.vram_bytes() > 0);
        assert_eq!(pipeline.pool_creation_count(), creations_before_reclaim + 1);

        // SAFETY: 本测试未提交任何 GPU 命令缓冲区，设备空闲。
        unsafe {
            pipeline.destroy_scratch(&gpu);
            pipeline.destroy_blur_targets(&gpu);
        }
        assert_eq!(pipeline.vram_bytes(), 0);
        gpu.destroy();
    }

    #[test]
    fn external_swapchain_initial_barriers_match_semaphore_wait_stages() {
        use ash::vk;

        let ext_image = <vk::Image as vk::Handle>::from_raw(0x1962);

        let scratch_copy = external_scratch_copy_init_barrier(ext_image);
        assert_eq!(scratch_copy.image, ext_image);
        assert_eq!(scratch_copy.old_layout, vk::ImageLayout::UNDEFINED);
        assert_eq!(
            scratch_copy.new_layout,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL
        );
        assert_eq!(
            scratch_copy.src_stage_mask,
            vk::PipelineStageFlags2::TRANSFER
        );
        assert_eq!(scratch_copy.src_access_mask, vk::AccessFlags2::NONE);
        assert_eq!(
            scratch_copy.dst_stage_mask,
            vk::PipelineStageFlags2::TRANSFER
        );
        assert_eq!(
            scratch_copy.dst_access_mask,
            vk::AccessFlags2::TRANSFER_WRITE
        );

        let resolve = external_srgb_premul_resolve_init_barrier(ext_image);
        assert_eq!(resolve.image, ext_image);
        assert_eq!(resolve.old_layout, vk::ImageLayout::UNDEFINED);
        assert_eq!(
            resolve.new_layout,
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL
        );
        assert_eq!(
            resolve.src_stage_mask,
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
        );
        assert_eq!(resolve.src_access_mask, vk::AccessFlags2::NONE);
        assert_eq!(
            resolve.dst_stage_mask,
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
        );
        assert_eq!(
            resolve.dst_access_mask,
            vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
        );
    }

    #[test]
    fn backdrop_blur_format_selects_rgba8_unorm() {
        use ash::vk;

        assert_eq!(
            super::select_backdrop_blur_format(),
            vk::Format::R8G8B8A8_UNORM
        );
    }

    #[test]
    fn backdrop_frag_clamps_half_res_uv_inside_valid_bounds() {
        let frag = include_str!("../shaders/backdrop.frag.slang");
        assert!(
            frag.contains("logical_size")
                && frag.contains("valid_size")
                && frag.contains("uv_min")
                && frag.contains("uv_max")
                && frag.contains("clamp("),
            "backdrop.frag must clamp half-resolution sampling strictly inside the valid inset region"
        );
        assert!(
            !frag.contains("rgba16f"),
            "backdrop.frag comments must reflect R8G8B8A8_UNORM rather than stale rgba16f"
        );
    }

    #[test]
    fn backdrop_blur_wall_clock_idle_reclaim_releases_and_rebuilds() {
        use ash::vk;
        use std::time::{Duration, Instant};

        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };

        let mut pipeline = BackdropBlurPipeline::new();
        assert_eq!(
            pipeline.idle_reclaim_duration(),
            super::DEFAULT_BLUR_IDLE_RECLAIM_DURATION
        );

        const FRAMES_IN_FLIGHT: u32 = 2;
        pipeline.set_idle_reclaim_frames(0);
        pipeline.set_idle_reclaim_duration(Duration::from_secs(5));

        let ext_color = Some((vk::Image::null(), vk::ImageView::null(), 320, 180));
        let ext_format = vk::Format::R8G8B8A8_UNORM;

        pipeline
            .begin_frame(
                &gpu,
                ext_color,
                ext_format,
                true,
                true,
                false,
                1,
                FRAMES_IN_FLIGHT,
            )
            .expect("active frame begin");
        let desc = unbound_graph::TextureDesc::new(256, 256, unbound_graph::TextureFormat::Rgba8);
        let handle = pipeline.blur.pool.acquire(desc);
        pipeline
            .blur
            .ensure_with_format(
                &gpu,
                handle.slot,
                desc,
                vk::Format::R8G8B8A8_UNORM,
                1,
                FRAMES_IN_FLIGHT,
            )
            .expect("ensure blur target");
        pipeline.blur.pending_releases.push(handle);
        pipeline.release_frame_pool_handles();
        let active_vram = pipeline.vram_bytes();
        assert!(active_vram > 0);
        let creations_before = pipeline.pool_creation_count();

        pipeline
            .begin_frame(
                &gpu,
                ext_color,
                ext_format,
                false,
                false,
                false,
                2,
                FRAMES_IN_FLIGHT,
            )
            .expect("idle frame start");
        assert!(!pipeline.reclaim_idle_if_expired(
            2,
            FRAMES_IN_FLIGHT,
            Instant::now() + Duration::from_secs(1),
        ));
        assert_eq!(pipeline.vram_bytes(), active_vram);

        assert!(pipeline.reclaim_idle_if_expired(
            3,
            FRAMES_IN_FLIGHT,
            Instant::now() + Duration::from_secs(6),
        ));
        let (targets_after, scratch_after, deferred_after) = pipeline.inventory();
        assert!(targets_after.is_empty());
        assert!(scratch_after.is_none());
        assert_eq!(deferred_after, active_vram);
        assert_eq!(pipeline.blur_idle_frames(), 0);
        assert_eq!(pipeline.scratch_idle_frames(), 0);

        pipeline.reap_retired(&gpu, 5);
        assert_eq!(pipeline.vram_bytes(), 0);

        pipeline
            .begin_frame(
                &gpu,
                ext_color,
                ext_format,
                true,
                true,
                false,
                6,
                FRAMES_IN_FLIGHT,
            )
            .expect("reopen after wall-clock reclaim");
        let reopened = pipeline.blur.pool.acquire(desc);
        pipeline
            .blur
            .ensure_with_format(
                &gpu,
                reopened.slot,
                desc,
                vk::Format::R8G8B8A8_UNORM,
                6,
                FRAMES_IN_FLIGHT,
            )
            .expect("reallocate blur target after wall-clock reclaim");
        pipeline.blur.pending_releases.push(reopened);
        pipeline.release_frame_pool_handles();
        assert!(pipeline.vram_bytes() > 0);
        assert_eq!(pipeline.pool_creation_count(), creations_before + 1);

        // SAFETY: 本测试未提交任何 GPU 命令缓冲区，设备空闲。
        unsafe {
            pipeline.destroy_scratch(&gpu);
            pipeline.destroy_blur_targets(&gpu);
        }
        assert_eq!(pipeline.vram_bytes(), 0);
        gpu.destroy();
    }

    #[test]
    fn backdrop_blur_1024x1024_pyramid_stays_within_3_5_mib_budget() {
        const BUDGET_BYTES: u64 = 3 * 1024 * 1024 + 512 * 1024;
        let dims = super::backdrop_blur_pyramid_level_dimensions(
            1024,
            1024,
            super::MAX_BACKDROP_BLUR_LEVELS,
        );
        assert_eq!(
            dims,
            vec![(512, 512), (256, 256), (128, 128), (64, 64), (32, 32)]
        );
        let total_bytes = super::backdrop_blur_pyramid_bytes(
            1024,
            1024,
            super::MAX_BACKDROP_BLUR_LEVELS,
            super::BACKDROP_BLUR_BYTES_PER_PIXEL,
        );
        assert_eq!(total_bytes, 1_396_736);
        assert!(
            total_bytes <= BUDGET_BYTES,
            "1024x1024 blur pyramid allocated {total_bytes} bytes, exceeding {BUDGET_BYTES}"
        );
        assert_eq!(super::DEFAULT_BLUR_IDLE_RECLAIM_FRAMES, 120);
        assert_eq!(
            super::DEFAULT_BLUR_IDLE_RECLAIM_DURATION,
            std::time::Duration::from_secs(5)
        );
    }
}
