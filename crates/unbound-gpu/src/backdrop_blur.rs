//! 应用内亚克力毛玻璃背景模糊与零拷贝外部纹理 Dual-Kawase 模糊管线。
//!
//! 负责背板分层切分规划、单轮高精度 Dual-Kawase 金字塔参数计算、256px 桶对齐离屏纹理池、
//! 外接无 `SAMPLED` 交换链的中转颜色缓冲、待录制零拷贝纹理模糊队列以及按帧代次延迟回收。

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

/// 单帧多段后景切分的安全上限（超出时严禁将更高 `split_z` 合并到末段，超限高层由上层降级为实底绘制）。
pub const MAX_BACKDROP_TIERS: usize = 4;

/// 应用内亚克力单轮 Dual-Kawase 金字塔的最大降采样级数（最高 1/32，覆盖 4K 高 DPI）。
pub(crate) const MAX_BACKDROP_BLUR_LEVELS: usize = 5;

/// 背景模糊金字塔的 256px 桶对齐步长（与 `ensure_depth_size` 对齐策略一致）。
const BLUR_BUCKET_PX: u32 = 256;

/// 模糊池与离屏中转颜色附件在连续空闲达到该帧数后自动触发延迟回收（约 2 秒 @ 60fps）。
pub(crate) const DEFAULT_BLUR_IDLE_RECLAIM_FRAMES: u32 = 120;

/// 模糊池与离屏中转颜色附件在连续空闲超过该墙钟时长后自动触发延迟回收（兜底事件驱动静止页无重绘）。
pub(crate) const DEFAULT_BLUR_IDLE_RECLAIM_DURATION: Duration = Duration::from_secs(5);

/// 背景模糊 Dual-Kawase 金字塔每像素字节数（4 B/px：`R8G8B8A8_UNORM`）。
#[cfg(test)]
pub(crate) const BACKDROP_BLUR_BYTES_PER_PIXEL: u64 = 4;

/// 返回背景模糊 Dual-Kawase 金字塔统一使用的 4 B/px 像素格式 `R8G8B8A8_UNORM`。
///
/// 背景模糊合成依赖 Alpha 通道区分实底内容与透明 DWM Mica/Tabbed 穿透区，
/// 且与 `backdrop_blur_down.comp` / `backdrop_blur_up.comp` 的 `rgba8` writeonly
/// 存储图像格式严格匹配，因此统一使用 `R8G8B8A8_UNORM`（配合半分辨率 L0 同样控制在低显存预算内）。
#[must_use]
pub(crate) const fn select_backdrop_blur_format() -> vk::Format {
    vk::Format::R8G8B8A8_UNORM
}

/// 计算从半分辨率 L0 起跳的 256px 桶对齐 Dual-Kawase 金字塔各级分配尺寸。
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

/// 估算给定渲染目标尺寸、金字塔级数与每像素字节数下的半分辨率起跳金字塔总分配字节数。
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

/// 按目标物理高斯标准差 `radius` 与渲染目标尺寸，解析推导无混叠单轮 Dual-Kawase
/// 金字塔级数与每级纹素偏移倍率（`0.5..=1.75`）。
///
/// 经典 SIGGRAPH 2015 Dual-Kawase（5-tap 降采 + 12 权重 8-tap 升采）在第 `k` 级
/// 产生的单轴方差近似为 `(1.8333 * offset^2 + 0.75) * 4^k`，总方差为等比求和
/// `(1.8333 * offset^2 + 0.75) * (4^levels - 1) / 3`。将每级偏移严格收敛在
/// `[0.5, 1.75]` 纹素内可消除跨纹素欠采样与重影，避免多轮盲跑导致模糊过度扩散。
#[must_use]
pub(crate) fn backdrop_blur_plan(radius: f32, width: u32, height: u32) -> (usize, f32) {
    // 兼容历史测试/调用传入 `radius <= 0.0` 时的保守默认模糊强度。
    let sigma = if radius.is_finite() && radius > 0.0 {
        radius.clamp(1.0, 96.0)
    } else {
        6.0
    };
    let mut max_levels = 1usize;
    for lvl in 2..=MAX_BACKDROP_BLUR_LEVELS {
        if (width >> lvl) >= 2 && (height >> lvl) >= 2 {
            max_levels = lvl;
        } else {
            break;
        }
    }
    // 优先选择在 `offset <= 1.5` 无混叠上限内即可覆盖目标 `sigma` 的最小金字塔级数。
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

/// UI 请求的毛玻璃背景虚化区域。
///
/// 矩形使用渲染目标的**物理像素**坐标。GPU 先绘制 `z < split_z` 的底层主场景，
/// 再使用 Dual-Kawase 滤镜模糊该矩形后方区域并按 `corner_radii` 圆角遮罩合成回目标，
/// 最后绘制 `z >= split_z` 的浮层自身半透明表面与内容。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BackdropRequest {
    /// 物理像素坐标 `(x, y, width, height)`。
    pub rect: [f32; 4],
    /// Dual-Kawase 模糊半径（物理像素）。
    pub radius: f32,
    /// 四角独立圆角半径 `(左上, 右上, 右下, 左下)`（物理像素）。
    pub corner_radii: [f32; 4],
    /// 所属图元所在的图层，保留供分层渲染器在对应图层下方精确合成。
    pub layer_key_prefix: u64,
    /// 底层场景与浮层的 Z 切分阈值：非零时渲染器先画 `z < split_z`，
    /// 再执行毛玻璃模糊与合成，最后以 `LOAD` 模式叠加 `z >= split_z` 的浮层图元。
    pub split_z: u16,
    /// 亚克力色调叠层（归一化 sRGB `rgb` 与 `tint_opacity`）；全零时仅输出纯模糊。
    pub tint_color: [f32; 4],
    /// 明度混合强度 `[0.0, 1.0]`（Fluent 2 / WinUI 3 Luminosity Blend）。
    pub luminosity_opacity: f32,
    /// 屏幕空间程序化微噪点强度（典型值 `0.015..=0.025`）。
    pub noise_opacity: f32,
    /// 背景色彩饱和度增强系数（`<= 0.0` 视为 `1.0` 不变）。
    pub saturation: f32,
    /// 超椭圆圆角指数（默认 `2.0`，经 `canonicalize_corner_n` 归一）。
    pub corner_n: f32,
    /// 整体淡入淡出透明度 `[0.0, 1.0]`（默认 `1.0`，同步调制两 Pass 擦除与预乘合成）。
    pub fade_opacity: f32,
}

impl BackdropRequest {
    /// 设置背板遮罩的超椭圆圆角指数（经 `canonicalize_corner_n` 归一）。
    #[inline]
    #[must_use]
    pub fn with_corner_n(mut self, n: f32) -> Self {
        self.corner_n = unbound_math::corner::canonicalize_corner_n(n);
        self
    }

    /// 设置整体淡入淡出透明度（钳制至 `[0.0, 1.0]`，非有限值回退 `1.0`）。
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

/// 收集本帧所有正 `split_z` 并去重升序排列，最多返回 [`MAX_BACKDROP_TIERS`] 个分段。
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

/// 计算本帧毛玻璃背板请求的浮层 Z 切分阈值（取全部正 `split_z` 的最小值）。
#[must_use]
#[allow(dead_code)]
pub(crate) fn backdrop_overlay_split_z(backdrops: &[BackdropRequest]) -> Option<u16> {
    let (tiers, count) = backdrop_overlay_split_tiers(backdrops);
    (count > 0).then_some(tiers[0])
}

/// 单 `tier_z` 内用于复用全屏 Dual-Kawase 模糊金字塔的确定性参数分组键。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct BackdropBlurPyramidKey {
    /// Dual-Kawase 金字塔降采样/升采样级数（`1..=MAX_BACKDROP_BLUR_LEVELS`）。
    pub levels: usize,
    /// 每级纹素偏移倍率 `f32::to_bits` 的规范化位表示。
    pub offset_bits: u32,
}

impl BackdropBlurPyramidKey {
    /// 由 `(levels, offset)` 构造规范化分组键（将 `-0.0` 归并到 `+0.0`）。
    #[must_use]
    pub fn from_plan(levels: usize, offset: f32) -> Self {
        let normalized = if offset == 0.0 { 0.0_f32 } else { offset };
        Self {
            levels,
            offset_bits: normalized.to_bits(),
        }
    }

    /// 还原用于 Dual-Kawase Push Constant 的每级纹素偏移倍率。
    #[must_use]
    pub const fn offset(self) -> f32 {
        f32::from_bits(self.offset_bits)
    }
}

/// 同 `tier_z` 内共享同一全屏 Dual-Kawase 金字塔的背板请求分组。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackdropPyramidGroup {
    /// 该分组共享的模糊金字塔参数键。
    pub key: BackdropBlurPyramidKey,
    /// 复用该金字塔输出纹理的请求在原始切片中的索引（保持提交顺序）。
    pub request_indices: Vec<usize>,
}

/// 单 `tier_z` 的全屏 Dual-Kawase 模糊金字塔复用规划结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TierBackdropPyramidPlan {
    /// 按首次出现顺序去重后的金字塔计算分组。
    pub groups: Vec<BackdropPyramidGroup>,
    /// 按原始请求提交顺序排列的 `(request_index, group_index)` 合成列表。
    pub ordered_composites: Vec<(usize, usize)>,
}

impl TierBackdropPyramidPlan {
    /// 当前分段是否存在需要合成的背板请求。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ordered_composites.is_empty()
    }

    /// 当前分段需要计算的全屏 Dual-Kawase 金字塔次数。
    #[must_use]
    pub fn pyramid_count(&self) -> usize {
        self.groups.len()
    }

    /// 当前分段需要执行的轻量裁剪区合成（`composite_backdrop`）次数。
    #[must_use]
    pub fn composite_count(&self) -> usize {
        self.ordered_composites.len()
    }
}

/// 单帧应用内亚克力背景模糊的确定性录制统计，供上层观测与 CI 性能门禁断言。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct BackdropBlurStats {
    /// 本帧实际录制了亚克力背板模糊的分段数（`<= MAX_BACKDROP_TIERS + 1`）。
    pub tier_count: u32,
    /// 本帧实际执行的全屏 Dual-Kawase 模糊金字塔总次数（同 `tier_z` 同参数复用计 1 次）。
    pub kawase_pyramid_count: u32,
    /// 本帧执行的背板裁剪区合成绘制（`composite_backdrop`）总次数。
    pub composite_count: u32,
}

/// 判断背板请求是否精确命中指定的 `tier_z` 分段。
///
/// 严禁将超出 [`MAX_BACKDROP_TIERS`] 的更高 `split_z` 请求合并进低层末段提前合成，
/// 避免中间层图元覆盖高层毛玻璃背景（ADR-0069）。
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

/// 为单个 `tier_z` 分段规划全屏 Dual-Kawase 模糊金字塔复用方案。
///
/// 同 `tier_z` 内具有相同 `(levels, offset_bits)` 的请求归并到同一分组，仅计算 1 次全屏金字塔，
/// 并按原始提交顺序各自执行轻量 `composite_backdrop` 裁剪合成，确保零视觉差异。
/// 仅精确匹配 `request.split_z == tier_z`；`_include_above_tier` 为兼容历史签名保留且不再吸收超限高层请求。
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

/// 将输入切片的全部背板请求作为单一分段规划全屏 Dual-Kawase 金字塔复用方案（供无切分全场景路径使用）。
#[must_use]
pub(crate) fn plan_all_backdrop_pyramids(
    backdrops: &[BackdropRequest],
    width: u32,
    height: u32,
) -> TierBackdropPyramidPlan {
    plan_backdrop_pyramids_filtered(backdrops, width, height, |_| true)
}

/// 纯函数推演整帧在给定渲染目标尺寸下的确定性亚克力模糊统计（与 GPU 录制路径完全一致）。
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

/// 按长边 `<= max_extent` 保持宽高比计算模糊输出尺寸（按源尺寸钳制，不放大）。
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

/// 将背景模糊逻辑维度向上对齐到 256px 桶尺寸，消除窗口拖拽缩放时的逐像素纹理重建。
#[inline]
const fn blur_bucket_dim(dim: u32) -> u32 {
    let clamped = if dim == 0 { 1 } else { dim };
    clamped.div_ceil(BLUR_BUCKET_PX) * BLUR_BUCKET_PX
}

/// 计算桶对齐纹理中有效逻辑子区域的归一化 UV 矩形 `[0, 0, logical_w / alloc_w, logical_h / alloc_h]`。
#[inline]
fn blur_uv_rect(logical: (u32, u32), alloc: (u32, u32)) -> [f32; 4] {
    let w = (logical.0 as f32 / alloc.0.max(1) as f32).clamp(0.0, 1.0);
    let h = (logical.1 as f32 / alloc.1.max(1) as f32).clamp(0.0, 1.0);
    [0.0, 0.0, w, h]
}

/// 经轻量块式显存子分配器创建背景模糊池离屏图像及其视图。
///
/// # Errors
/// 当无匹配设备本地内存类型、子分配失败或驱动拒绝创建图像/视图时返回 [`GpuError`]。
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

/// 离屏池单个槽位持有的驱动图像资源。
struct BlurTexture {
    desc: unbound_graph::TextureDesc,
    vk_format: vk::Format,
    image: vk::Image,
    alloc: SubAllocation<vk::DeviceMemory>,
    view: vk::ImageView,
    /// 驱动报告的图像内存需求字节数（`requirements.size`）。
    allocation_bytes: u64,
}

/// 待在当前帧命令缓冲区中录制的零拷贝纹理模糊任务。
#[derive(Clone, Debug)]
struct PendingTextureBlur {
    source_slot: u32,
    source_uv_rect: [f32; 4],
    dst_slot: u32,
    plan: TextureBlurPlan,
    dst_newly_created: bool,
}

/// 透明预乘 Resolve 路径的 `R8_UNORM` 字形权重 MRT 辅助附件（仅 `needs_srgb_premul_resolve` 时分配）。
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

    /// # Safety
    /// 必须确保图像不再被任何在飞命令缓冲区引用。
    unsafe fn destroy(self, gpu: &Gpu) {
        // SAFETY: 调用方保证已无在飞命令缓冲区引用该字形权重附件。
        unsafe {
            gpu.device.destroy_image_view(self.view, None);
            gpu.device.destroy_image(self.image, None);
            gpu.device.free_memory(self.memory, None);
        }
    }
}

/// 外接无 `SAMPLED` 用途交换链图像需要渲染背板模糊或透明预乘 Resolve 时使用的离屏中转颜色附件。
struct BackdropScratch {
    format: vk::Format,
    width: u32,
    height: u32,
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    layout: vk::ImageLayout,
    /// 驱动实际分配的设备本地显存字节数（`requirements.size`）。
    allocation_bytes: u64,
    /// 仅在透明预乘 Resolve 路径按需分配的 `R8_UNORM` 字形权重辅助附件。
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

    /// # Safety
    /// 必须确保图像不再被任何在飞命令缓冲区引用。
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

/// 背景模糊暂存目标及其校验渲染图。
///
/// [`OffscreenPool`](unbound_graph::OffscreenPool) 负责槽位簿记；本结构体拥有 Vulkan 图像。
/// 槽位跨帧保留图像，因此稳态下零资源创建、零描述符写入。
struct BlurTargets {
    pool: unbound_graph::OffscreenPool,
    /// 空闲回收重置池之前累计创建的离屏图像总数，保持 `pool_creation_count` 单调递增。
    prior_pool_creations: u64,
    textures: Vec<Option<BlurTexture>>,
    /// 因规格变化或连续空闲回收退役的旧模糊图像，延迟至对应帧围栏退役后再销毁。
    deferred_destroys: DeferredDestroyQueue<BlurTexture>,
    /// 本帧内已获取但暂缓归还的模糊池槽位，防止同帧后续模糊 Pass 复用并覆盖仍在录制中的图像。
    pending_releases: Vec<unbound_graph::PooledTexture>,
    /// 当前帧录制期间单调递增的模糊描述符集游标。
    set_cursor: usize,
    /// 描述 拷贝 → 模糊 → 合成 流程的已编译渲染图。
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

    /// 返回当前是否持有至少一张活跃的离屏模糊池图像。
    #[must_use]
    fn has_active_textures(&self) -> bool {
        self.textures.iter().any(Option::is_some)
    }

    /// 返回背景虚化池累计创建的图像总数（跨空闲回收单调递增）。
    #[must_use]
    fn creation_count(&self) -> u64 {
        self.prior_pool_creations
            .saturating_add(self.pool.creation_count())
    }

    /// 将所有当前活跃的离屏模糊池图像转入延迟销毁队列，并重置池槽位与描述符绑定缓存。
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

    /// 声明背景虚化处理链并由渲染图校验合法性。
    ///
    /// 渲染图仅在初始化时编译一次。
    fn compile_graph() -> unbound_graph::CompiledGraph {
        use unbound_graph::{PassKind, RenderGraph, TextureDesc, TextureFormat, TextureRole};

        let mut graph = RenderGraph::new();
        let desc = TextureDesc::new(1, 1, TextureFormat::Rgba8);
        let scene = graph.add_texture(
            desc,
            TextureRole::External, // 场景颜色附件
        );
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

    /// 确保 `slot` 持有匹配 `desc` 与默认映射格式的图像并返回其视图。
    ///
    /// 第二个返回值若为 `true`，表示图像刚被（重）创建，尚需执行 `UNDEFINED → GENERAL` 布局转换。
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

    /// 确保 `slot` 持有匹配 `desc` 与显式 `vk_format` 的子分配图像并返回其视图。
    ///
    /// 第二个返回值若为 `true`，表示图像刚被（重）创建，尚需执行 `UNDEFINED → GENERAL` 布局转换。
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
            // 严禁在命令缓冲区录制期或上一帧仍在飞期间立即销毁旧图像；统一延后至围栏退役后回收。
            self.deferred_destroys
                .defer(current_frame, frames_in_flight, old);
        }
        let (image, alloc, view, allocation_bytes) = create_suballocated_blur_image(
            gpu,
            desc.width,
            desc.height,
            vk_format,
            // ADR-0083 限定修订：引擎内部瞬态 BlurTargets 追加 TRANSFER_SRC，供 Inspect 按需截存。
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

    /// # Safety
    /// 设备必须处于空闲状态。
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

/// 应用内亚克力模糊与零拷贝纹理模糊子管线：收拢模糊池、待处理任务与中转附件状态。
pub(crate) struct BackdropBlurPipeline {
    /// 背景模糊暂存目标与渲染图。
    blur: BlurTargets,
    /// 待在当前帧命令缓冲区中录制的零拷贝外部纹理模糊任务队列。
    pending_texture_blurs: Vec<PendingTextureBlur>,
    /// 外接无 `SAMPLED` 用途的交换链图像需要渲染 `BackdropRequest` 时使用的离屏中转附件。
    backdrop_scratch: Option<BackdropScratch>,
    /// 尺寸、格式变更或连续空闲回收退役的旧中转附件延迟销毁队列。
    deferred_scratch_destroys: DeferredDestroyQueue<BackdropScratch>,
    /// 本帧是否通过 `backdrop_scratch` 渲染并在末尾拷贝回 `external_color`。
    using_backdrop_scratch: bool,
    /// 本帧是否启用 `R8_UNORM` 字形权重 MRT 附件（仅透明预乘 Resolve 路径为真）。
    using_glyph_weight: bool,
    /// 触发模糊池与中转附件自动延迟回收所需的连续空闲帧数阈值（`0` 表示禁用自动回收）。
    idle_reclaim_frames: u32,
    /// 触发模糊池与中转附件自动延迟回收所需的连续空闲墙钟时长阈值（`Duration::ZERO` 表示禁用）。
    idle_reclaim_duration: Duration,
    /// `BlurTargets` 连续未使用的帧数计数。
    blur_idle_frames: u32,
    /// `BlurTargets` 进入连续空闲状态的墙钟起始时间。
    blur_idle_since: Option<Instant>,
    /// `BackdropScratch` 连续未使用的帧数计数。
    scratch_idle_frames: u32,
    /// `BackdropScratch` 进入连续空闲状态的墙钟起始时间。
    scratch_idle_since: Option<Instant>,
    /// 最近一帧录制的确定性亚克力背景模糊统计（金字塔次数、合成次数与分段数）。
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
    /// 创建应用内亚克力与纹理模糊子管线。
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

    /// 配置连续空闲自动回收阈值（帧数；设为 `0` 时禁用帧计数回收）。
    #[cfg(test)]
    pub(crate) fn set_idle_reclaim_frames(&mut self, frames: u32) {
        self.idle_reclaim_frames = frames;
    }

    /// 返回当前配置的连续空闲自动回收帧数阈值。
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn idle_reclaim_frames(&self) -> u32 {
        self.idle_reclaim_frames
    }

    /// 配置连续空闲自动回收墙钟时长阈值（设为 `Duration::ZERO` 时禁用墙钟回收）。
    #[cfg(test)]
    pub(crate) fn set_idle_reclaim_duration(&mut self, duration: Duration) {
        self.idle_reclaim_duration = duration;
    }

    /// 返回当前配置的连续空闲自动回收墙钟时长阈值。
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn idle_reclaim_duration(&self) -> Duration {
        self.idle_reclaim_duration
    }

    /// 返回当前 `BlurTargets` 累计连续空闲帧数。
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn blur_idle_frames(&self) -> u32 {
        self.blur_idle_frames
    }

    /// 返回当前 `BackdropScratch` 累计连续空闲帧数。
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn scratch_idle_frames(&self) -> u32 {
        self.scratch_idle_frames
    }

    /// 判断给定空闲帧数与起始时间是否达到帧计数或墙钟回收阈值。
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

    /// 在无重绘帧的事件驱动空闲期或下次唤醒检查时，按墙钟时长触发闲置模糊池与中转附件的延迟回收。
    ///
    /// 返回是否实际将至少一类资源转入延迟销毁队列。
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

    /// 背景虚化池累计创建的图像数量（稳态帧复用全部槽位，该计数不再增长）。
    #[must_use]
    pub(crate) fn pool_creation_count(&self) -> u64 {
        self.blur.creation_count()
    }

    /// 最近一帧录制的确定性亚克力背景模糊统计（分段数、金字塔次数与合成次数）。
    #[must_use]
    pub(crate) const fn last_frame_stats(&self) -> BackdropBlurStats {
        self.last_frame_stats
    }

    /// 最近一帧实际执行的全屏 Dual-Kawase 金字塔计算次数。
    #[must_use]
    pub(crate) const fn last_frame_kawase_pyramid_count(&self) -> u32 {
        self.last_frame_stats.kawase_pyramid_count
    }

    /// 当前背景虚化池、中转颜色附件与延迟销毁队列占用的显存总字节数。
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

    /// 枚举当前背景虚化池桶纹理、中转颜色附件与延迟销毁字节数。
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

    /// 在每帧录制开始时重置描述符集游标、按需启用离屏中转颜色缓冲，并追踪连续空闲帧以延迟回收闲置显存。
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

    /// 本帧是否经由离屏中转附件渲染。
    #[must_use]
    pub(crate) const fn is_using_scratch(&self) -> bool {
        self.using_backdrop_scratch
    }

    /// 若本帧启用了离屏中转附件，返回 `(image, view, width, height, layout)`。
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

    /// 更新当前激活中转附件的跟踪布局（仅当本帧使用中转附件时生效）。
    pub(crate) fn set_scratch_layout(&mut self, layout: vk::ImageLayout) {
        if self.using_backdrop_scratch
            && let Some(scratch) = &mut self.backdrop_scratch
        {
            scratch.layout = layout;
        }
    }

    /// 本帧是否启用了 `R8_UNORM` 字形权重 MRT 附件（仅透明预乘 Resolve 路径为真）。
    #[must_use]
    pub(crate) const fn is_using_glyph_weight(&self) -> bool {
        self.using_glyph_weight
    }

    /// 若本帧启用了字形权重 MRT 附件，返回 `(image, view, layout)`。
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

    /// 更新当前激活字形权重 MRT 附件的跟踪布局。
    pub(crate) fn set_glyph_weight_layout(&mut self, layout: vk::ImageLayout) {
        if self.using_glyph_weight
            && let Some(scratch) = &mut self.backdrop_scratch
            && let Some(gw) = &mut scratch.glyph_weight
        {
            gw.layout = layout;
        }
    }

    /// 若本帧启用了离屏中转附件，则将其拷贝回 `external_color` 并转换至最终呈现或附件布局。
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

    /// 若本帧启用了离屏中转附件且需要透明预乘 sRGB Resolve，则执行全屏 Resolve Pass，
    /// 将线性预乘离屏像素精确转换为 DWM 所需的 sRGB 空间预乘字节并输出至 `external_color`。
    ///
    /// # Errors
    /// 当描述符集分配失败时返回 [`GpuError`]。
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

    /// 帧录制末尾归还本帧暂缓释放的全部模糊池槽位句柄。
    pub(crate) fn release_frame_pool_handles(&mut self) {
        for handle in self.blur.pending_releases.drain(..) {
            self.blur.pool.release(handle);
        }
    }

    /// 将一个零拷贝纹理模糊任务入队，并对同目标 `dst_slot` 执行原地合并去重。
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

    /// 当前帧是否存在待录制的零拷贝外部纹理模糊 Pass。
    #[must_use]
    pub(crate) fn has_pending_texture_blurs(&self) -> bool {
        !self.pending_texture_blurs.is_empty()
    }

    /// 在当前帧命令缓冲区中录制所有待处理的零拷贝外部纹理模糊计算 Pass。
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
                // 复用模糊池图像前确保上一帧片元采样或计算读写已对本次计算写入完全可见，防止跨帧 WAR/WAW 竞争。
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
                // 仅在首轮第 0 步降采样时应用源图集裁剪区域，后续步骤全部在独立全幅纹理空间中执行。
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

    /// 为全部背板请求按单一分段执行金字塔复用模糊与裁剪合成。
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

    /// 仅为精确匹配指定 `tier_z` 分段的背板请求执行模糊与合成（严禁吸收更高 `split_z` 超限请求）。
    ///
    /// 同 `tier_z` 内按 `(levels, offset_bits)` 复用全屏 Dual-Kawase 金字塔，
    /// 每个唯一参数分组仅计算 1 次全屏模糊，随后各请求按原始顺序执行轻量 `composite_backdrop`。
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

    /// 回收已完成在飞帧引用的旧模糊纹理与中转颜色附件。
    pub(crate) fn reap_retired(&mut self, gpu: &Gpu, completed_frame: u64) {
        self.blur.reap_retired(gpu, completed_frame);
        self.deferred_scratch_destroys
            .drain_ready_with(completed_frame, |scratch| {
                // SAFETY: 对应帧围栏已退役，中转附件不再被 GPU 引用。
                unsafe { scratch.destroy(gpu) };
            });
    }

    /// 销毁当前与延迟队列中的中转颜色附件。
    ///
    /// # Safety
    /// 调用方须确保设备已空闲。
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

    /// 销毁模糊离屏池中的全部图像与延迟销毁队列。
    ///
    /// # Safety
    /// 调用方须确保设备已空闲。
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

    /// 按规划好的金字塔分组执行单段全屏 Dual-Kawase 计算与轻量裁剪区合成。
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

        // 1. 将当前分段的底层场景颜色附件一次性转换为着色器只读采样源，
        //    使同分段内所有唯一金字塔分组共享同一份未修改的底层场景快照。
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

        // 2. 每个 `(levels, offset_bits)` 分组仅执行 1 次全屏 Dual-Kawase 降采样/升采样金字塔。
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

        // 3. 将颜色附件一次性切回 `COLOR_ATTACHMENT_OPTIMAL`，在单次动态渲染 Pass 内
        //    按原始请求顺序为每个背板执行轻量 `composite_backdrop` 裁剪合成。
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

    /// 按给定的 `(levels, offset)` 参数执行 1 轮全屏 Dual-Kawase 降采样/升采样金字塔，
    /// 并返回绑定半分辨率 L0 模糊输出 `mip_views[0]` 的合成描述符集。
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

        // 单轮 Dual-Kawase 金字塔统一使用 4 B/px 的 `R8G8B8A8_UNORM`，与
        // `backdrop_blur_down.comp` / `backdrop_blur_up.comp` 的 `rgba8` writeonly
        // 5-tap 核严格匹配；L0 从半分辨率起跳并维持 256px 桶对齐消除缩放抖动。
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

        // 单轮 Dual-Kawase 降采样：scene -> mip[0]（半分辨率）-> ... -> mip[levels - 1]。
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

        // 单轮 Dual-Kawase 升采样：mip[levels - 1] -> ... -> mip[0]（半分辨率输出）。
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

    /// 将新建模糊图像转换到计算着色器可读写的 `GENERAL` 布局。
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

    /// 将预分配描述符集指向源/目标图像对并无条件写入描述符。
    ///
    /// 严禁按原始 `vk::ImageView` 句柄值缓存跳过更新：外部纹理、视频表面或模糊池图像销毁后，
    /// 驱动（如 NVIDIA）会立即复用已释放的 `VkImageView` 句柄值；同时 sRGB 预乘 Resolve 亦会
    /// 覆写同槽位描述符集。若按原始句柄命中旧缓存，计算着色器将采样/写入已释放显存并诱发闪黑与 `DeviceLost`。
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

    /// 调度一步 Dual-Kawase 计算并插入屏障使写入对下一读取者可见。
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

    /// 在单次动态渲染 Pass 内，将本分段规划好的全部背板按原始提交顺序合成回目标颜色附件。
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
                // `request.radius` 表示 Dual-Kawase 模糊半径，`request.corner_radii` 才是四角圆角半径；
                // 不再将全零圆角误回退为模糊半径，避免直角或小圆角背板被错误裁切。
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
                // 逐请求先擦除（`dst * (1 - cov)`）再叠加预乘模糊（`ONE / ONE`），
                // 避免同分段多个重叠背板在加法阶段互相累加。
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

/// 单个背景模糊金字塔桶纹理的只读显存元信息。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlurTargetInfo {
    pub slot: usize,
    pub width: u32,
    pub height: u32,
    pub format: vk::Format,
    pub allocation_bytes: u64,
}

/// 离屏中转颜色附件的只读显存元信息。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct BackdropScratchInfo {
    pub width: u32,
    pub height: u32,
    pub format: vk::Format,
    pub allocation_bytes: u64,
    pub active_this_frame: bool,
}

/// 构造 `finish_frame_scratch_copy` 路径下外部交换链图像的初始布局转换屏障。
///
/// `src_stage` 对齐队列提交信号量等待的 `TRANSFER` 阶段，确保 `UNDEFINED -> TRANSFER_DST_OPTIMAL`
/// 布局转换严格发生在 `image_available` 就绪之后，消除 `SYNC-HAZARD-WRITE-AFTER-PRESENT`。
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

/// 构造 `finish_frame_srgb_premul_resolve` 路径下外部交换链图像的初始布局转换屏障。
///
/// `src_stage` 对齐队列提交信号量等待的 `COLOR_ATTACHMENT_OUTPUT` 阶段，确保
/// `UNDEFINED -> COLOR_ATTACHMENT_OPTIMAL` 布局转换严格发生在 `image_available` 就绪之后。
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
        let (lvl0, off0) = backdrop_blur_plan(0.0, 1920, 1080);
        assert!((2..=3).contains(&lvl0));
        assert!((0.5..=1.75).contains(&off0));

        let (lvl20, off20) = backdrop_blur_plan(20.0, 1920, 1080);
        assert_eq!(lvl20, 4);
        assert!((0.5..=1.75).contains(&off20));

        let (lvl30, off30) = backdrop_blur_plan(30.0, 1920, 1080);
        assert_eq!(lvl30, 5);
        assert!((0.5..=1.75).contains(&off30));

        // 极小目标受限于分辨率上限时仍必须保持合法级数与安全偏移。
        let (lvl_tiny, off_tiny) = backdrop_blur_plan(20.0, 8, 8);
        assert_eq!(lvl_tiny, 2);
        assert!((0.5..=1.75).contains(&off_tiny));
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
        // 源尺寸小于高档位上限时必须保持原尺寸，不放大。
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
        // 非法上限 0 仍钳制到至少 1x1。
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

        // 首次写入目标槽位 60（新建），随后同一帧覆盖为新源槽位 51（复用）须保留 `dst_newly_created = true`。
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
        // 原始交错提交顺序必须严格保留，确保零视觉差异。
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
        // 跨 tier_z 同半径请求各自独立计算金字塔（每层采样不同的场景快照）。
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

        // 超出 MAX_BACKDROP_TIERS 的第 5/6 层严禁被末段 tiers[3] 提前吸收合成，
        // 即使调用方传入 true 亦严格只匹配 split_z == 1300，避免中间层图元覆盖高层毛玻璃。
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

        // 配置确定性空闲回收阈值 N = 3，并发在飞帧数 = 2。
        const IDLE_LIMIT: u32 = 3;
        const FRAMES_IN_FLIGHT: u32 = 2;
        pipeline.set_idle_reclaim_frames(IDLE_LIMIT);

        let ext_color = Some((vk::Image::null(), vk::ImageView::null(), 320, 180));
        let ext_format = vk::Format::R8G8B8A8_UNORM;

        // 第 1 帧：打开毛玻璃浮层，分配 BackdropScratch 与 2 张 BlurTargets 池纹理。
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

        // 第 2~3 帧：连续空闲 2 帧（< N），资源保持常驻以支持快速重开不抖动。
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

        // 第 4 帧：中途再次出现毛玻璃请求，空闲计数清零且不触发回收。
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

        // 第 5~7 帧：关闭毛玻璃浮层并经历连续 N = 3 帧空闲，第 7 帧将全部模糊目标与中转附件转入延迟回收队列。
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

        // 围栏尚未推进到 `7 + FRAMES_IN_FLIGHT = 9` 前不提前销毁，保证在飞帧安全。
        pipeline.reap_retired(&gpu, 8);
        assert_eq!(pipeline.vram_bytes(), active_vram);

        // 围栏推进到第 9 帧后彻底释放全部 Vulkan 资源，`vram_bytes` 严格归零。
        pipeline.reap_retired(&gpu, 9);
        assert_eq!(pipeline.vram_bytes(), 0);
        assert_eq!(pipeline.inventory().2, 0);

        // 回收后再次打开毛玻璃浮层可按需重建，且 `pool_creation_count` 保持单调递增。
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

        // 禁用帧计数回收，仅依赖墙钟超时验证事件驱动静止页不重绘时也能触发回收。
        const FRAMES_IN_FLIGHT: u32 = 2;
        pipeline.set_idle_reclaim_frames(0);
        pipeline.set_idle_reclaim_duration(Duration::from_secs(5));

        let ext_color = Some((vk::Image::null(), vk::ImageView::null(), 320, 180));
        let ext_format = vk::Format::R8G8B8A8_UNORM;

        // 第 1 帧：打开毛玻璃浮层，分配 BackdropScratch 与 1 张 BlurTargets 池纹理。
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

        // 第 2 帧：进入空闲态，记录墙钟起始时间，但尚未超过 5 秒阈值。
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

        // 模拟无重绘静止 6 秒后触发墙钟回收，将资源转入延迟销毁队列。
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

        // 围栏推进至 `3 + FRAMES_IN_FLIGHT = 5` 后显存归零。
        pipeline.reap_retired(&gpu, 5);
        assert_eq!(pipeline.vram_bytes(), 0);

        // 再次渲染可无缝重建。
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
        // 512^2 + 256^2 + 128^2 + 64^2 + 32^2 = 349_184 px, * 4 B/px = 1_396_736 B (~1.33 MiB)。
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
