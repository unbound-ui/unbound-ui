use ash::vk;
use unbound_math::Rect;

use crate::device::{Gpu, GpuError, MemoryKind};

pub const MIN_VIEWPORT_RENDER_SCALE: f32 = 0.25;

pub const MAX_VIEWPORT_RENDER_SCALE: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct ViewportId(pub u64);

impl ViewportId {
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewportMsaa {
    #[default]
    X1,
    X4,
}

impl ViewportMsaa {
    #[must_use]
    pub const fn vk_sample_count(self) -> vk::SampleCountFlags {
        match self {
            Self::X1 => vk::SampleCountFlags::TYPE_1,
            Self::X4 => vk::SampleCountFlags::TYPE_4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewportDepthMode {
    #[default]
    Standard,
    ReverseZ,
}

impl ViewportDepthMode {
    #[must_use]
    pub const fn clear_depth(self) -> f32 {
        match self {
            Self::Standard => 1.0,
            Self::ReverseZ => 0.0,
        }
    }
}

#[must_use]
pub fn clamp_render_scale(scale: f32) -> f32 {
    if !scale.is_finite() {
        return MAX_VIEWPORT_RENDER_SCALE;
    }
    scale.clamp(MIN_VIEWPORT_RENDER_SCALE, MAX_VIEWPORT_RENDER_SCALE)
}

#[must_use]
pub fn compute_viewport_physical_extent(
    logical_width: f32,
    logical_height: f32,
    effective_scale: f32,
    render_scale: f32,
) -> Option<(u32, u32)> {
    if !logical_width.is_finite()
        || !logical_height.is_finite()
        || !effective_scale.is_finite()
        || logical_width <= 0.0
        || logical_height <= 0.0
        || effective_scale <= 0.0
    {
        return None;
    }
    let scale = f64::from(effective_scale) * f64::from(clamp_render_scale(render_scale));
    let w = (f64::from(logical_width) * scale).round();
    let h = (f64::from(logical_height) * scale).round();
    if !w.is_finite() || !h.is_finite() || w < 1.0 || h < 1.0 {
        return None;
    }
    if w > f64::from(u32::MAX) || h > f64::from(u32::MAX) {
        return None;
    }
    Some((w as u32, h as u32))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewportColorSpace {
    #[default]
    SrgbEncodedUnorm8,
    LinearRgba16F,
}

impl ViewportColorSpace {
    #[must_use]
    pub const fn vk_format(self) -> vk::Format {
        match self {
            Self::SrgbEncodedUnorm8 => vk::Format::R8G8B8A8_UNORM,
            Self::LinearRgba16F => vk::Format::R16G16B16A16_SFLOAT,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RenderTargetMode {
    #[default]
    HostManaged,
    ExternalGraph,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportRenderPassDesc {
    pub viewport_id: ViewportId,
    pub sample_count: ViewportMsaa,
    pub depth_mode: ViewportDepthMode,
    pub color_space: ViewportColorSpace,
    pub target_mode: RenderTargetMode,
    pub clear_color: [f32; 4],
    pub render_scale: f32,
    pub bounds: Rect,
    pub bindless_slot: u32,
}

impl ViewportRenderPassDesc {
    #[must_use]
    pub fn new(viewport_id: ViewportId) -> Self {
        Self {
            viewport_id,
            sample_count: ViewportMsaa::default(),
            depth_mode: ViewportDepthMode::default(),
            color_space: ViewportColorSpace::default(),
            target_mode: RenderTargetMode::default(),
            clear_color: [0.0, 0.0, 0.0, 1.0],
            render_scale: MAX_VIEWPORT_RENDER_SCALE,
            bounds: Rect::ZERO,
            bindless_slot: 0,
        }
    }

    #[must_use]
    pub fn clamped_render_scale(&self) -> f32 {
        clamp_render_scale(self.render_scale)
    }
}

pub struct ViewportDeviceContext<'a> {
    gpu: &'a Gpu,
    pub instance: &'a ash::Instance,
    pub physical: vk::PhysicalDevice,
    pub device: &'a ash::Device,
    pub properties: &'a vk::PhysicalDeviceProperties,
    pub memory_properties: &'a vk::PhysicalDeviceMemoryProperties,
    pub graphics_queue_family: u32,
    pub frames_in_flight: usize,
    pub khr_dynamic_rendering: &'a ash::khr::dynamic_rendering::Device,
    pub khr_synchronization2: &'a ash::khr::synchronization2::Device,
    pub bindless_set_layout: vk::DescriptorSetLayout,
}

impl<'a> ViewportDeviceContext<'a> {
    #[must_use]
    pub(crate) fn new(gpu: &'a Gpu, bindless_set_layout: vk::DescriptorSetLayout) -> Self {
        Self {
            gpu,
            instance: &gpu.instance,
            physical: gpu.physical,
            device: &gpu.device,
            properties: &gpu.properties,
            memory_properties: &gpu.memory_properties,
            graphics_queue_family: gpu.families.graphics,
            frames_in_flight: gpu.frames_in_flight() as usize,
            khr_dynamic_rendering: &gpu.khr_dynamic_rendering,
            khr_synchronization2: &gpu.khr_synchronization2,
            bindless_set_layout,
        }
    }

    #[must_use]
    pub fn memory_type_index_for_bits(&self, bits: u32, kind: MemoryKind) -> Option<u32> {
        self.gpu.memory_type_index_for_bits(bits, kind)
    }

    pub fn with_single_time_cmd<R>(
        &self,
        record: impl FnOnce(&ash::Device, vk::CommandBuffer) -> Result<R, GpuError>,
    ) -> Result<R, GpuError> {
        self.gpu
            .with_single_time(|cmd| record(&self.gpu.device, cmd))
    }
}

impl core::fmt::Debug for ViewportDeviceContext<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ViewportDeviceContext")
            .field("physical", &self.physical)
            .field("graphics_queue_family", &self.graphics_queue_family)
            .field("frames_in_flight", &self.frames_in_flight)
            .field("bindless_set_layout", &self.bindless_set_layout)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewportFrameInfo {
    pub frame_index: u64,
    pub frame_slot: usize,
    pub completed_generation: u64,
    pub bindless_set: vk::DescriptorSet,
}

pub struct ViewportPrePassContext<'a> {
    pub device: &'a ash::Device,
    pub cmd: vk::CommandBuffer,
    pub extent: (u32, u32),
    pub color_format: vk::Format,
    pub depth_format: vk::Format,
    pub sample_count: ViewportMsaa,
    pub desc: &'a ViewportRenderPassDesc,
    pub frame: ViewportFrameInfo,
    pub resolve_image: vk::Image,
    pub resolve_view: vk::ImageView,
    pub depth_image: vk::Image,
    pub depth_view: vk::ImageView,
    pub khr_dynamic_rendering: &'a ash::khr::dynamic_rendering::Device,
    pub khr_synchronization2: &'a ash::khr::synchronization2::Device,
    pub bindless_set_layout: vk::DescriptorSetLayout,
}

impl core::fmt::Debug for ViewportPrePassContext<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ViewportPrePassContext")
            .field("cmd", &self.cmd)
            .field("extent", &self.extent)
            .field("color_format", &self.color_format)
            .field("depth_format", &self.depth_format)
            .field("sample_count", &self.sample_count)
            .field("desc", &self.desc)
            .field("frame", &self.frame)
            .finish_non_exhaustive()
    }
}

pub struct ViewportPassContext<'a> {
    pub device: &'a ash::Device,
    pub cmd: vk::CommandBuffer,
    pub extent: (u32, u32),
    pub color_format: vk::Format,
    pub depth_format: vk::Format,
    pub sample_count: ViewportMsaa,
    pub desc: &'a ViewportRenderPassDesc,
    pub frame: ViewportFrameInfo,
    pub resolve_image: vk::Image,
    pub resolve_view: vk::ImageView,
    pub msaa_color_image: Option<vk::Image>,
    pub msaa_color_view: Option<vk::ImageView>,
    pub depth_image: vk::Image,
    pub depth_view: vk::ImageView,
    pub khr_dynamic_rendering: &'a ash::khr::dynamic_rendering::Device,
    pub khr_synchronization2: &'a ash::khr::synchronization2::Device,
    pub bindless_set_layout: vk::DescriptorSetLayout,
}

impl core::fmt::Debug for ViewportPassContext<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ViewportPassContext")
            .field("cmd", &self.cmd)
            .field("extent", &self.extent)
            .field("color_format", &self.color_format)
            .field("depth_format", &self.depth_format)
            .field("sample_count", &self.sample_count)
            .field("desc", &self.desc)
            .field("frame", &self.frame)
            .finish_non_exhaustive()
    }
}

pub trait CustomViewportPass: Send + Sync + core::fmt::Debug {
    fn viewport_id(&self) -> ViewportId;

    fn debug_label(&self) -> Option<&str> {
        None
    }

    fn render_pass_desc(&self) -> ViewportRenderPassDesc {
        ViewportRenderPassDesc::new(self.viewport_id())
    }

    fn on_attach(&mut self, _dev: &ViewportDeviceContext<'_>) -> Result<(), GpuError> {
        Ok(())
    }

    fn on_detach(&mut self, _dev: &ViewportDeviceContext<'_>) {}

    fn vram_bytes(&self) -> u64 {
        0
    }

    fn pre_render(&mut self, _ctx: &ViewportPrePassContext<'_>) {}

    fn record_pass(&mut self, ctx: &ViewportPassContext<'_>);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewportReadback {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub rgba8: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_id_msaa_and_depth_mode_helpers_match_contract() {
        let id = ViewportId::new(42);
        assert_eq!(id.raw(), 42);
        assert_eq!(ViewportId::default().raw(), 0);
        assert!(ViewportId::new(1) < ViewportId::new(2));

        assert_eq!(ViewportMsaa::default(), ViewportMsaa::X1);
        assert_eq!(
            ViewportMsaa::X1.vk_sample_count(),
            vk::SampleCountFlags::TYPE_1
        );
        assert_eq!(
            ViewportMsaa::X4.vk_sample_count(),
            vk::SampleCountFlags::TYPE_4
        );

        assert_eq!(ViewportDepthMode::default(), ViewportDepthMode::Standard);
        assert_eq!(ViewportDepthMode::Standard.clear_depth(), 1.0);
        assert_eq!(ViewportDepthMode::ReverseZ.clear_depth(), 0.0);

        assert_eq!(
            ViewportColorSpace::default(),
            ViewportColorSpace::SrgbEncodedUnorm8
        );
        assert_eq!(
            ViewportColorSpace::SrgbEncodedUnorm8.vk_format(),
            vk::Format::R8G8B8A8_UNORM
        );
        assert_eq!(
            ViewportColorSpace::LinearRgba16F.vk_format(),
            vk::Format::R16G16B16A16_SFLOAT
        );
        assert_eq!(RenderTargetMode::default(), RenderTargetMode::HostManaged);

        let desc = ViewportRenderPassDesc::new(id);
        assert_eq!(desc.color_space, ViewportColorSpace::SrgbEncodedUnorm8);
        assert_eq!(desc.target_mode, RenderTargetMode::HostManaged);
    }

    #[test]
    fn clamp_render_scale_and_physical_extent_handle_edge_cases() {
        assert_eq!(clamp_render_scale(f32::NAN), MAX_VIEWPORT_RENDER_SCALE);
        assert_eq!(clamp_render_scale(f32::INFINITY), MAX_VIEWPORT_RENDER_SCALE);
        assert_eq!(
            clamp_render_scale(f32::NEG_INFINITY),
            MAX_VIEWPORT_RENDER_SCALE
        );
        assert_eq!(clamp_render_scale(0.1), MIN_VIEWPORT_RENDER_SCALE);
        assert_eq!(clamp_render_scale(2.5), MAX_VIEWPORT_RENDER_SCALE);
        assert_eq!(clamp_render_scale(0.5), 0.5);

        assert_eq!(
            compute_viewport_physical_extent(100.0, 50.0, 2.0, 0.5),
            Some((100, 50))
        );
        assert_eq!(
            compute_viewport_physical_extent(100.0, 50.0, 1.5, f32::NAN),
            Some((150, 75))
        );
        assert_eq!(compute_viewport_physical_extent(0.0, 50.0, 1.0, 1.0), None);
        assert_eq!(
            compute_viewport_physical_extent(100.0, -10.0, 1.0, 1.0),
            None
        );
        assert_eq!(
            compute_viewport_physical_extent(100.0, 50.0, 0.0, 1.0),
            None
        );
        assert_eq!(
            compute_viewport_physical_extent(f32::NAN, 50.0, 1.0, 1.0),
            None
        );
        assert_eq!(compute_viewport_physical_extent(0.2, 50.0, 1.0, 0.25), None);
        assert_eq!(
            compute_viewport_physical_extent(4_294_967_296.0, 50.0, 1.0, 1.0),
            None
        );

        let mut desc = ViewportRenderPassDesc::new(ViewportId::new(7));
        desc.render_scale = 0.1;
        assert_eq!(desc.clamped_render_scale(), MIN_VIEWPORT_RENDER_SCALE);
    }
}
