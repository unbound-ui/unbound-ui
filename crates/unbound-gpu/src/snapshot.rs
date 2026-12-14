//! Offscreen GPU snapshot texture for zero-copy cross-window element drag previews.
//!
//! Rasterizes an [`crate::frame::SceneUpload`] on the source [`crate::frame::Renderer`]
//! with transparent `RGBA(0, 0, 0, 0)` clear and optional right/bottom alpha feathering,
//! yielding a [`SharedSnapshotTexture`] in `SHADER_READ_ONLY_OPTIMAL` layout that can be
//! zero-copy sampled by any [`crate::frame::Renderer`] sharing the same `Arc<Gpu>` via
//! [`crate::frame::Renderer::register_external_texture`].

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

/// Raw Vulkan handles owned by a [`SharedSnapshotTexture`] for deferred destruction.
#[derive(Debug)]
pub(crate) struct SharedSnapshotGpuResources {
    gpu: Arc<Gpu>,
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    sampler: vk::Sampler,
}

impl SharedSnapshotGpuResources {
    pub(crate) fn destroy_now(self) {
        let device = &self.gpu.device;
        // SAFETY: Called either from `DeferredDestroyQueue` after `frames_in_flight` retirement
        // or from `Drop` when the caller guarantees GPU references have been released.
        unsafe {
            device.destroy_sampler(self.sampler, None);
            device.destroy_image_view(self.view, None);
            device.destroy_image(self.image, None);
            device.free_memory(self.memory, None);
        }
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
        let w = width.max(1);
        let h = height.max(1);
        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT
            | vk::ImageUsageFlags::SAMPLED
            | vk::ImageUsageFlags::TRANSFER_SRC
            | vk::ImageUsageFlags::TRANSFER_DST;
        // SAFETY: Creates a standalone 2D color attachment + sampled image owned by `SharedSnapshotTexture`.
        let (image, memory, view, _) =
            unsafe { RenderTarget::create_image_sized(&gpu, w, h, COLOR_FORMAT, usage, false)? };
        let sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .max_lod(0.0);
        // SAFETY: Device is alive via `Arc<Gpu>`, and on error we roll back image/view/memory.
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
            resources: Some(SharedSnapshotGpuResources {
                gpu,
                image,
                memory,
                view,
                sampler,
            }),
            width: w,
            height: h,
            logical_size,
            dpi_scale,
            format: COLOR_FORMAT,
        })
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
    use super::{SnapshotFeather, compute_snapshot_physical_size};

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
}
