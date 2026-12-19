//! Offscreen GPU snapshot texture for zero-copy cross-window element drag previews
//! and pre-overlay main-frame ROI GPU Blit captures.
//!
//! Rasterizes an [`crate::frame::SceneUpload`] on the source [`crate::frame::Renderer`]
//! with transparent `RGBA(0, 0, 0, 0)` clear and optional right/bottom alpha feathering,
//! yielding a [`SharedSnapshotTexture`] in `SHADER_READ_ONLY_OPTIMAL` layout that can be
//! zero-copy sampled by any [`crate::frame::Renderer`] sharing the same `Arc<Gpu>` via
//! [`crate::frame::Renderer::register_external_texture`].

use std::collections::VecDeque;
use std::sync::Arc;

use ash::vk;

use crate::device::{Gpu, GpuError};
use crate::frame::RenderTarget;
use crate::pipeline::COLOR_FORMAT;

/// Right and bottom edge alpha feathering widths in logical dp.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct SnapshotFeather {
    /// Right-edge transparent feathering width in logical dp (`0.0` disables right feathering).
    pub right_dp: f32,
    /// Bottom-edge transparent feathering height in logical dp (`0.0` disables bottom feathering).
    pub bottom_dp: f32,
}

impl SnapshotFeather {
    /// No edge feathering.
    pub const NONE: Self = Self {
        right_dp: 0.0,
        bottom_dp: 0.0,
    };

    /// Returns `true` when neither edge requires alpha feathering.
    #[inline]
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.right_dp <= 0.0 && self.bottom_dp <= 0.0
    }
}

/// Computes physical pixel dimensions `(width, height)` for a snapshot given logical dp size and DPI scale.
#[must_use]
pub fn compute_snapshot_physical_size(logical_size: [f32; 2], dpi_scale: f32) -> (u32, u32) {
    let scale = if dpi_scale.is_finite() {
        dpi_scale.clamp(0.5, 4.0)
    } else {
        1.0
    };
    let w = if logical_size[0].is_finite() {
        (logical_size[0].max(1.0) * scale).ceil().clamp(1.0, 4096.0) as u32
    } else {
        1
    };
    let h = if logical_size[1].is_finite() {
        (logical_size[1].max(1.0) * scale).ceil().clamp(1.0, 4096.0) as u32
    } else {
        1
    };
    (w, h)
}

/// 主帧后 ROI GPU Blit 降采样捕获最大目标物理宽度（像素）。
pub const MAX_PREVIEW_SNAPSHOT_WIDTH: u32 = 768;

/// 主帧后 ROI GPU Blit 降采样捕获最大目标物理高度（像素）。
pub const MAX_PREVIEW_SNAPSHOT_HEIGHT: u32 = 768;

/// 默认预浮层深度截断阈值（与 `unbound_abi::LayerTier::PAGE_CHROME_BASE` 前的哨兵间隙对齐）。
///
/// 仅捕获 `LayerTier::Flow`（`z <= 999`）页面内容层，结构性屏蔽 `PageChrome` / `ImmersiveStage`、
/// `GlobalIsland`、`TransientPopup`、`GlobalNotice`、`ModalStack` 与 `TopMost` 浮层污染。
pub const DEFAULT_PRE_OVERLAY_Z_CUTOFF: u16 = 1_000;

/// 围栏退役快照纹理有界回收池最大驻留条目硬顶。
pub const MAX_RECYCLED_SNAPSHOT_COUNT: usize = 4;

/// 围栏退役快照纹理有界回收池最大总显存字节硬顶（6 MiB）。
pub const MAX_RECYCLED_SNAPSHOT_BYTES: u64 = 6_291_456;

/// 将请求物理像素 ROI `[x, y, width, height]` 夹紧至主帧实际颜色附件边界 `(src_w, src_h)` 内。
///
/// 当源附件任一维度为 `0` 时返回 `None`；否则保证返回的宽、高至少为 `1` 且完全落在附件范围内。
#[must_use]
pub fn clamp_roi_physical(roi: [u32; 4], src_extent: (u32, u32)) -> Option<[u32; 4]> {
    let (src_w, src_h) = src_extent;
    if src_w == 0 || src_h == 0 {
        return None;
    }
    let x0 = roi[0].min(src_w.saturating_sub(1));
    let y0 = roi[1].min(src_h.saturating_sub(1));
    let x1 = roi[0]
        .saturating_add(roi[2].max(1))
        .min(src_w)
        .max(x0.saturating_add(1));
    let y1 = roi[1]
        .saturating_add(roi[3].max(1))
        .min(src_h)
        .max(y0.saturating_add(1));
    Some([x0, y0, x1 - x0, y1 - y0])
}

/// 计算主帧后 ROI GPU Blit 降采样捕获的目标物理尺寸 `(dst_w, dst_h)`。
///
/// * 保持源 ROI 纵横比；
/// * 目标尺寸自动封顶不超过 `max_size` 且强制不超过 `768×768`；
/// * 仅降采样不放大（源 ROI 小于上限时保留原尺寸，最小 `1×1`）。
#[must_use]
pub fn compute_roi_blit_target_size(src_roi_size: (u32, u32), max_size: (u32, u32)) -> (u32, u32) {
    let cap_w = max_size.0.clamp(1, MAX_PREVIEW_SNAPSHOT_WIDTH);
    let cap_h = max_size.1.clamp(1, MAX_PREVIEW_SNAPSHOT_HEIGHT);
    let sw = src_roi_size.0.max(1);
    let sh = src_roi_size.1.max(1);
    if sw <= cap_w && sh <= cap_h {
        return (sw, sh);
    }
    let scale = (f64::from(cap_w) / f64::from(sw)).min(f64::from(cap_h) / f64::from(sh));
    let dst_w = (f64::from(sw) * scale).round().clamp(1.0, f64::from(cap_w)) as u32;
    let dst_h = (f64::from(sh) * scale).round().clamp(1.0, f64::from(cap_h)) as u32;
    (dst_w, dst_h)
}

/// 判断源 ROI 降采样至目标尺寸是否需要两步线性 Blit 抗混叠。
///
/// 当源 ROI 宽度或高度超过对应目标尺寸的 `2×`（即长边缩放比 `> 2.0`）时返回 `true`。
#[must_use]
pub const fn needs_two_step_roi_blit(src_roi_size: (u32, u32), dst_size: (u32, u32)) -> bool {
    src_roi_size.0 > dst_size.0.saturating_mul(2) || src_roi_size.1 > dst_size.1.saturating_mul(2)
}

/// 计算两步线性 Blit 降采样的中间过渡纹理物理尺寸 `(mid_w, mid_h)`。
///
/// 取目标尺寸的 `2×` 并夹紧至源 ROI 尺寸，使第二步恰好执行 `2:1` 均匀双线性滤波，
/// 同时将瞬态中间纹理封顶在 `<= 1536×1536` 物理像素以内。
#[must_use]
pub fn compute_two_step_intermediate_size(
    src_roi_size: (u32, u32),
    dst_size: (u32, u32),
) -> (u32, u32) {
    let src_w = src_roi_size.0.max(1);
    let src_h = src_roi_size.1.max(1);
    let dst_w = dst_size.0.max(1);
    let dst_h = dst_size.1.max(1);
    let mid_w = dst_w.saturating_mul(2).min(src_w).max(dst_w);
    let mid_h = dst_h.saturating_mul(2).min(src_h).max(dst_h);
    (mid_w, mid_h)
}

/// 主帧后 ROI GPU Blit 降采样捕获请求。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PostFrameRoiCaptureRequest {
    /// 源 ROI 物理像素矩形 `[x, y, width, height]`（超出主帧颜色附件时自动夹紧）。
    pub roi_physical: [u32; 4],
    /// 目标最大物理尺寸 `(max_w, max_h)`（自动封顶 `<= 768×768`）。
    pub max_target_size: (u32, u32),
    /// 写入产物 [`SharedSnapshotTexture::logical_size`] 的逻辑尺寸（dp）。
    pub logical_size: [f32; 2],
    /// 写入产物 [`SharedSnapshotTexture::dpi_scale`] 的 DPI 缩放倍率。
    pub dpi_scale: f32,
    /// 可选预浮层深度截断阈值（默认 `Some(DEFAULT_PRE_OVERLAY_Z_CUTOFF)` 即 `1000`）。
    ///
    /// * `Some(cutoff)`：仅捕获 `z < cutoff` 的内容层与 `split_z < cutoff` 的内容区亚克力，
    ///   在 `BackdropComposite(split_z >= cutoff)` 与 `UiPass(z >= cutoff)` 之前执行 ROI Blit；
    /// * `None`：在整帧全部浮层绘制完成后执行全帧 ROI Blit（仅用于显式全帧截屏场景）。
    pub max_z_cutoff: Option<u16>,
}

impl PostFrameRoiCaptureRequest {
    /// 以物理像素 ROI `[x, y, width, height]` 构造主帧后捕获请求（默认封顶 `768×768`，预浮层截断 `1000`）。
    #[must_use]
    pub fn from_physical_rect(roi_physical: [u32; 4], dpi_scale: f32) -> Self {
        let scale = if dpi_scale.is_finite() {
            dpi_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        let logical_w = (roi_physical[2].max(1) as f32) / scale;
        let logical_h = (roi_physical[3].max(1) as f32) / scale;
        Self {
            roi_physical,
            max_target_size: (MAX_PREVIEW_SNAPSHOT_WIDTH, MAX_PREVIEW_SNAPSHOT_HEIGHT),
            logical_size: [logical_w, logical_h],
            dpi_scale: scale,
            max_z_cutoff: Some(DEFAULT_PRE_OVERLAY_Z_CUTOFF),
        }
    }

    /// 以逻辑像素 ROI `[x, y, width, height]`（dp）与 DPI 倍率构造主帧后捕获请求（默认预浮层截断 `1000`）。
    #[must_use]
    pub fn from_logical_rect(roi_logical: [f32; 4], dpi_scale: f32) -> Self {
        let scale = if dpi_scale.is_finite() {
            dpi_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        let x = if roi_logical[0].is_finite() {
            (roi_logical[0].max(0.0) * scale).floor().max(0.0) as u32
        } else {
            0
        };
        let y = if roi_logical[1].is_finite() {
            (roi_logical[1].max(0.0) * scale).floor().max(0.0) as u32
        } else {
            0
        };
        let w = if roi_logical[2].is_finite() {
            (roi_logical[2].max(1.0) * scale).ceil().max(1.0) as u32
        } else {
            1
        };
        let h = if roi_logical[3].is_finite() {
            (roi_logical[3].max(1.0) * scale).ceil().max(1.0) as u32
        } else {
            1
        };
        let logical_w = if roi_logical[2].is_finite() {
            roi_logical[2].max(1.0)
        } else {
            1.0
        };
        let logical_h = if roi_logical[3].is_finite() {
            roi_logical[3].max(1.0)
        } else {
            1.0
        };
        Self {
            roi_physical: [x, y, w, h],
            max_target_size: (MAX_PREVIEW_SNAPSHOT_WIDTH, MAX_PREVIEW_SNAPSHOT_HEIGHT),
            logical_size: [logical_w, logical_h],
            dpi_scale: scale,
            max_z_cutoff: Some(DEFAULT_PRE_OVERLAY_Z_CUTOFF),
        }
    }

    /// 覆盖目标最大物理尺寸（仍受全局 `768×768` 硬顶约束）。
    #[must_use]
    pub const fn with_max_target_size(mut self, max_w: u32, max_h: u32) -> Self {
        self.max_target_size = (max_w, max_h);
        self
    }

    /// 覆盖预浮层深度截断阈值（`None` 表示捕获含全部浮层的整帧画面）。
    #[must_use]
    pub const fn with_max_z_cutoff(mut self, max_z_cutoff: Option<u16>) -> Self {
        self.max_z_cutoff = max_z_cutoff;
        self
    }
}

/// 主帧后 ROI GPU Blit 降采样捕获结果。
#[derive(Debug)]
pub struct PostFrameRoiCaptureResult {
    /// 最终处于 `SHADER_READ_ONLY_OPTIMAL` 布局的共享快照纹理（`COLOR_FORMAT` 硬件 sRGB）。
    pub texture: SharedSnapshotTexture,
    /// 实际夹紧后的源物理像素 ROI `[x, y, width, height]`。
    pub clamped_roi_physical: [u32; 4],
    /// 本次捕获是否触发了两步线性 Blit 降采样（源 ROI 宽或高 `> 2×` 目标尺寸）。
    pub used_two_step_blit: bool,
}

/// [`SharedSnapshotTexture`] 与持久两步降采样 Scratch 持有的底层 Vulkan 资源句柄。
#[derive(Debug)]
pub(crate) struct SharedSnapshotGpuResources {
    gpu: Arc<Gpu>,
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    sampler: vk::Sampler,
    width: u32,
    height: u32,
    format: vk::Format,
    allocation_bytes: u64,
}

impl SharedSnapshotGpuResources {
    /// 分配一张 `COLOR_FORMAT`（`B8G8R8A8_SRGB`）设备本地 2D 纹理及线性夹边采样器。
    pub(crate) fn allocate(gpu: Arc<Gpu>, width: u32, height: u32) -> Result<Self, GpuError> {
        let w = width.max(1);
        let h = height.max(1);
        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT
            | vk::ImageUsageFlags::SAMPLED
            | vk::ImageUsageFlags::TRANSFER_SRC
            | vk::ImageUsageFlags::TRANSFER_DST;
        // SAFETY: 创建由 `SharedSnapshotGpuResources` 独占管理的 2D 颜色附件与采样图像。
        let (image, memory, view, allocation_bytes) =
            unsafe { RenderTarget::create_image_sized(&gpu, w, h, COLOR_FORMAT, usage, false)? };
        let sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .max_lod(0.0);
        // SAFETY: 逻辑设备由 `Arc<Gpu>` 保活；创建采样器失败时完整回滚已分配的图像、视图与设备内存。
        let sampler = match unsafe { gpu.device.create_sampler(&sampler_info, None) } {
            Ok(s) => s,
            Err(err) => {
                unsafe {
                    gpu.device.destroy_image_view(view, None);
                    gpu.device.destroy_image(image, None);
                    gpu.device.free_memory(memory, None);
                }
                return Err(GpuError::from(err));
            }
        };
        Ok(Self {
            gpu,
            image,
            memory,
            view,
            sampler,
            width: w,
            height: h,
            format: COLOR_FORMAT,
            allocation_bytes,
        })
    }

    #[inline]
    pub(crate) const fn image(&self) -> vk::Image {
        self.image
    }

    #[inline]
    pub(crate) const fn width(&self) -> u32 {
        self.width
    }

    #[inline]
    pub(crate) const fn height(&self) -> u32 {
        self.height
    }

    #[inline]
    pub(crate) const fn format(&self) -> vk::Format {
        self.format
    }

    #[inline]
    pub(crate) const fn allocation_bytes(&self) -> u64 {
        self.allocation_bytes
    }

    pub(crate) fn destroy_now(self) {
        let device = &self.gpu.device;
        // SAFETY: 仅在 `DeferredDestroyQueue` 完成 `frames_in_flight` 围栏退役、
        // 回收池空闲淘汰或调用方已等待 GPU 空闲后执行销毁。
        unsafe {
            device.destroy_sampler(self.sampler, None);
            device.destroy_image_view(self.view, None);
            device.destroy_image(self.image, None);
            device.free_memory(self.memory, None);
        }
    }
}

/// 待在飞帧围栏退役的快照资源条目（记录是否允许回收入池及发起时的清理世代号）。
#[derive(Debug)]
pub(crate) struct RetiredSnapshotEntry {
    pub(crate) resources: SharedSnapshotGpuResources,
    pub(crate) recyclable: bool,
    pub(crate) recycle_epoch: u64,
}

/// 围栏退役后的同尺寸快照纹理有界回收池（FIFO 淘汰，硬顶 `<= 4` 项且 `<= 6 MiB`）。
///
/// 仅接纳已确认无外部引用且经 `DeferredDestroyQueue` 完成 `frames_in_flight` 围栏退役的
/// 闲置 Vulkan 资源，杜绝跨帧/跨窗原位覆写竞争，并在稳态高频更新下实现零 `vkAllocateMemory`。
#[derive(Debug, Default)]
pub(crate) struct RecycledSnapshotPool {
    entries: VecDeque<SharedSnapshotGpuResources>,
    total_bytes: u64,
}

impl RecycledSnapshotPool {
    /// 尝试将已围栏退役的空闲纹理收入回收池；超容量或超字节硬顶时按 FIFO 立即销毁最旧项。
    pub(crate) fn push_or_destroy(&mut self, res: SharedSnapshotGpuResources) {
        let bytes = res.allocation_bytes();
        if bytes > MAX_RECYCLED_SNAPSHOT_BYTES {
            res.destroy_now();
            return;
        }
        while self.entries.len() >= MAX_RECYCLED_SNAPSHOT_COUNT
            || self.total_bytes.saturating_add(bytes) > MAX_RECYCLED_SNAPSHOT_BYTES
        {
            if let Some(oldest) = self.entries.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(oldest.allocation_bytes());
                oldest.destroy_now();
            } else {
                break;
            }
        }
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        self.entries.push_back(res);
    }

    /// 按 `(width, height, format)` 精确弹出一个已退役的闲置纹理资源供复用。
    pub(crate) fn acquire(
        &mut self,
        width: u32,
        height: u32,
        format: vk::Format,
    ) -> Option<SharedSnapshotGpuResources> {
        let pos = self
            .entries
            .iter()
            .position(|e| e.width() == width && e.height() == height && e.format() == format)?;
        let res = self.entries.remove(pos)?;
        self.total_bytes = self.total_bytes.saturating_sub(res.allocation_bytes());
        Some(res)
    }

    /// 立即销毁回收池内全部空闲纹理并将驻留字节数归零。
    pub(crate) fn clear_and_destroy(&mut self) {
        while let Some(res) = self.entries.pop_front() {
            res.destroy_now();
        }
        self.total_bytes = 0;
    }

    /// 返回当前回收池驻留的纹理条目数（`<= MAX_RECYCLED_SNAPSHOT_COUNT`）。
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// 返回当前回收池驻留的总显存字节数（`<= MAX_RECYCLED_SNAPSHOT_BYTES`）。
    #[inline]
    pub(crate) const fn total_bytes(&self) -> u64 {
        self.total_bytes
    }
}

/// Device-local offscreen snapshot texture shared across windows on the same [`Gpu`].
///
/// The image is rasterized in `COLOR_FORMAT` (`B8G8R8A8_SRGB`) with transparent
/// `RGBA(0, 0, 0, 0)` clear and transitioned to `SHADER_READ_ONLY_OPTIMAL` so any
/// [`crate::frame::Renderer`] on the same `Arc<Gpu>` can sample it zero-copy via
/// [`crate::frame::Renderer::register_external_texture`].
#[derive(Debug)]
pub struct SharedSnapshotTexture {
    resources: Option<SharedSnapshotGpuResources>,
    width: u32,
    height: u32,
    logical_size: [f32; 2],
    dpi_scale: f32,
    format: vk::Format,
}

impl SharedSnapshotTexture {
    /// Allocates a new device-local snapshot texture and linear clamp-to-edge sampler.
    pub(crate) fn allocate(
        gpu: Arc<Gpu>,
        width: u32,
        height: u32,
        logical_size: [f32; 2],
        dpi_scale: f32,
    ) -> Result<Self, GpuError> {
        let resources = SharedSnapshotGpuResources::allocate(gpu, width, height)?;
        Ok(Self::from_recycled_resources(
            resources,
            logical_size,
            dpi_scale,
        ))
    }

    /// 从已围栏退役的 [`SharedSnapshotGpuResources`] 零分配重建共享快照纹理包装。
    pub(crate) fn from_recycled_resources(
        resources: SharedSnapshotGpuResources,
        logical_size: [f32; 2],
        dpi_scale: f32,
    ) -> Self {
        let width = resources.width();
        let height = resources.height();
        let format = resources.format();
        Self {
            resources: Some(resources),
            width,
            height,
            logical_size,
            dpi_scale,
            format,
        }
    }

    /// Underlying Vulkan image handle.
    #[must_use]
    pub fn image(&self) -> vk::Image {
        self.resources
            .as_ref()
            .map_or(vk::Image::null(), |r| r.image)
    }

    /// Shader-readable image view (`SHADER_READ_ONLY_OPTIMAL` after rasterization).
    #[must_use]
    pub fn view(&self) -> vk::ImageView {
        self.resources
            .as_ref()
            .map_or(vk::ImageView::null(), |r| r.view)
    }

    /// Linear clamp-to-edge sampler for `Renderer::register_external_texture`.
    #[must_use]
    pub fn sampler(&self) -> vk::Sampler {
        self.resources
            .as_ref()
            .map_or(vk::Sampler::null(), |r| r.sampler)
    }

    /// Physical pixel extent `(width, height)`.
    #[must_use]
    pub const fn physical_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Logical size in dp `[width, height]`.
    #[must_use]
    pub const fn logical_size(&self) -> [f32; 2] {
        self.logical_size
    }

    /// Rasterization DPI scale factor.
    #[must_use]
    pub const fn dpi_scale(&self) -> f32 {
        self.dpi_scale
    }

    /// Pixel format (`COLOR_FORMAT`).
    #[must_use]
    pub const fn format(&self) -> vk::Format {
        self.format
    }

    /// 驱动实际分配的设备内存字节数。
    #[must_use]
    pub fn allocation_bytes(&self) -> u64 {
        self.resources
            .as_ref()
            .map_or(0, SharedSnapshotGpuResources::allocation_bytes)
    }

    /// Reference to the owning [`Gpu`] device.
    #[must_use]
    pub fn gpu(&self) -> Option<&Arc<Gpu>> {
        self.resources.as_ref().map(|r| &r.gpu)
    }

    /// Extracts raw resources for deferred retirement by [`crate::frame::Renderer`].
    pub(crate) fn take_resources(&mut self) -> Option<SharedSnapshotGpuResources> {
        self.resources.take()
    }
}

impl Drop for SharedSnapshotTexture {
    fn drop(&mut self) {
        if let Some(res) = self.resources.take() {
            res.destroy_now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_PRE_OVERLAY_Z_CUTOFF, MAX_PREVIEW_SNAPSHOT_HEIGHT, MAX_PREVIEW_SNAPSHOT_WIDTH,
        MAX_RECYCLED_SNAPSHOT_BYTES, MAX_RECYCLED_SNAPSHOT_COUNT, PostFrameRoiCaptureRequest,
        SnapshotFeather, clamp_roi_physical, compute_roi_blit_target_size,
        compute_snapshot_physical_size, compute_two_step_intermediate_size,
        needs_two_step_roi_blit,
    };

    #[test]
    fn snapshot_feather_is_empty_check() {
        assert!(SnapshotFeather::NONE.is_empty());
        assert!(
            !SnapshotFeather {
                right_dp: 24.0,
                bottom_dp: 0.0
            }
            .is_empty()
        );
        assert!(
            !SnapshotFeather {
                right_dp: 0.0,
                bottom_dp: 16.0
            }
            .is_empty()
        );
    }

    #[test]
    fn compute_snapshot_physical_size_scales_and_clamps() {
        assert_eq!(
            compute_snapshot_physical_size([200.0, 150.0], 2.0),
            (400, 300)
        );
        assert_eq!(
            compute_snapshot_physical_size([420.0, 320.0], 1.5),
            (630, 480)
        );
        assert_eq!(compute_snapshot_physical_size([0.0, -5.0], 1.0), (1, 1));
    }

    #[test]
    fn compute_roi_blit_target_size_preserves_aspect_and_caps_768x768() {
        // 16:10 高分屏整窗降采样按长边封顶 768x480。
        assert_eq!(
            compute_roi_blit_target_size(
                (2560, 1600),
                (MAX_PREVIEW_SNAPSHOT_WIDTH, MAX_PREVIEW_SNAPSHOT_HEIGHT)
            ),
            (768, 480)
        );
        // 16:9 保持纵横比。
        assert_eq!(
            compute_roi_blit_target_size((1920, 1080), (1024, 1024)),
            (768, 432)
        );
        // 1:1 方屏整窗降采样封顶 768x768。
        assert_eq!(
            compute_roi_blit_target_size((1600, 1600), (1024, 1024)),
            (768, 768)
        );
        // 竖屏按高封顶 768 保持纵横比。
        assert_eq!(
            compute_roi_blit_target_size((800, 1200), (768, 768)),
            (512, 768)
        );
        // 小于上限不放大。
        assert_eq!(
            compute_roi_blit_target_size((240, 150), (768, 768)),
            (240, 150)
        );
    }

    #[test]
    fn two_step_roi_blit_threshold_and_intermediate_size() {
        assert!(!needs_two_step_roi_blit((1536, 960), (768, 480)));
        assert!(needs_two_step_roi_blit((1537, 960), (768, 480)));
        assert!(needs_two_step_roi_blit((1536, 961), (768, 480)));
        assert_eq!(
            compute_two_step_intermediate_size((2560, 1600), (768, 480)),
            (1536, 960)
        );
        assert_eq!(
            compute_two_step_intermediate_size((1920, 1080), (768, 432)),
            (1536, 864)
        );
        assert_eq!(
            compute_two_step_intermediate_size((2000, 2000), (768, 768)),
            (1536, 1536)
        );
    }

    #[test]
    fn clamp_roi_physical_and_logical_request_conversion() {
        assert_eq!(
            clamp_roi_physical([100, 50, 900, 800], (640, 480)),
            Some([100, 50, 540, 430])
        );
        assert_eq!(clamp_roi_physical([0, 0, 10, 10], (0, 480)), None);
        let req = PostFrameRoiCaptureRequest::from_logical_rect([10.0, 20.0, 400.0, 250.0], 1.5);
        assert_eq!(req.roi_physical, [15, 30, 600, 375]);
        assert_eq!(req.max_target_size, (768, 768));
        assert_eq!(req.logical_size, [400.0, 250.0]);
        assert_eq!(req.max_z_cutoff, Some(DEFAULT_PRE_OVERLAY_Z_CUTOFF));
        let full = req.with_max_z_cutoff(None);
        assert_eq!(full.max_z_cutoff, None);
        let custom = req.with_max_z_cutoff(Some(10_000));
        assert_eq!(custom.max_z_cutoff, Some(10_000));
        assert_eq!(MAX_RECYCLED_SNAPSHOT_COUNT, 4);
        assert_eq!(MAX_RECYCLED_SNAPSHOT_BYTES, 6_291_456);
    }
}
