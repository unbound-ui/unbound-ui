//! 自定义离屏 GPU 视口渲染 Pass 协议与物理分辨率计算。
//!
//! 统一封装 `unbound-gpu` 领域无关的离屏自定义视口渲染管线公共契约：
//! * [`ViewportId`]：多实例自定义视口的稳定强类型标识；
//! * [`ViewportMsaa`] 与 [`ViewportDepthMode`]：采样数（1x / 4x MSAA）与深度模式（Standard / Reverse-Z）；
//! * [`ViewportColorSpace`] 与 [`RenderTargetMode`]：离屏色彩空间与渲染目标托管模式；
//! * [`ViewportDeviceContext`] 与 [`ViewportFrameInfo`]：受控设备上下文与帧同步/Bindless 视图；
//! * [`ViewportRenderPassDesc`]、[`ViewportPrePassContext`]、[`ViewportPassContext`] 与 [`CustomViewportPass`]：两阶段自定义录制回调契约；
//! * [`ViewportReadback`]：离屏 RGBA8 像素回读结果载体。

use ash::vk;
use unbound_math::Rect;

use crate::device::{Gpu, GpuError, MemoryKind};

/// 3D 视口最小渲染分辨率缩放倍率（防止过低采样导致退化）。
pub const MIN_VIEWPORT_RENDER_SCALE: f32 = 0.25;

/// 3D 视口最大渲染分辨率缩放倍率（原生物理像素 1:1）。
pub const MAX_VIEWPORT_RENDER_SCALE: f32 = 1.0;

/// 3D 视口强类型唯一标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct ViewportId(pub u64);

impl ViewportId {
    /// 以原始 `u64` 数值构造视口标识。
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    /// 返回底层原始 `u64` 数值。
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// 离屏 3D 视口多重采样抗锯齿（MSAA）级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewportMsaa {
    /// 单采样（关闭 MSAA）。
    #[default]
    X1,
    /// 4x MSAA（硬件不支持时由渲染器安全回退至 1x）。
    X4,
}

impl ViewportMsaa {
    /// 转换为 Vulkan `VkSampleCountFlags`。
    #[must_use]
    pub const fn vk_sample_count(self) -> vk::SampleCountFlags {
        match self {
            Self::X1 => vk::SampleCountFlags::TYPE_1,
            Self::X4 => vk::SampleCountFlags::TYPE_4,
        }
    }
}

/// 离屏 3D 视口深度缓冲约定模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewportDepthMode {
    /// 标准深度范围 `[0.0, 1.0]`，远平面为 `1.0`。
    #[default]
    Standard,
    /// Reverse-Z 深度范围 `[1.0, 0.0]`，远平面为 `0.0`，显著提升远距离浮点精度。
    ReverseZ,
}

impl ViewportDepthMode {
    /// 返回对应深度模式下的清屏深度值。
    #[must_use]
    pub const fn clear_depth(self) -> f32 {
        match self {
            Self::Standard => 1.0,
            Self::ReverseZ => 0.0,
        }
    }
}

/// 将视口渲染分辨率缩放倍率钳制至 `[0.25, 1.0]`（非有限值回退为 `1.0`）。
#[must_use]
pub fn clamp_render_scale(scale: f32) -> f32 {
    if !scale.is_finite() {
        return MAX_VIEWPORT_RENDER_SCALE;
    }
    scale.clamp(MIN_VIEWPORT_RENDER_SCALE, MAX_VIEWPORT_RENDER_SCALE)
}

/// 按逻辑尺寸、有效 DPI 缩放与渲染分辨率倍率计算离屏物理像素尺寸。
///
/// 当宽、高或有效缩放非正/非有限，或取整后任意一维小于 `1` 像素时返回 `None`。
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

/// 离屏 3D 视口颜色附件的色彩空间与像素格式契约。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewportColorSpace {
    /// 默认路径：sRGB 编码的 `R8G8B8A8_UNORM` 离屏目标。
    ///
    /// 外部引擎在内部完成线性光照与色调映射后，经 `linear_to_srgb` 输出至该附件，
    /// 与主 UI 着色器默认 `flags: 0`（执行 `srgb_to_linear`）及 RGBA8 回读严格闭环。
    #[default]
    SrgbEncodedUnorm8,
    /// 预留扩展路径：线性空间 `R16G16B16A16_SFLOAT` HDR 离屏目标（供二期按需接入）。
    LinearRgba16F,
}

impl ViewportColorSpace {
    /// 返回该色彩空间契约对应的 Vulkan 图像格式。
    #[must_use]
    pub const fn vk_format(self) -> vk::Format {
        match self {
            Self::SrgbEncodedUnorm8 => vk::Format::R8G8B8A8_UNORM,
            Self::LinearRgba16F => vk::Format::R16G16B16A16_SFLOAT,
        }
    }
}

/// 离屏 3D 视口渲染目标的 Dynamic Rendering 托管模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RenderTargetMode {
    /// 默认宿主托管模式：宿主自动执行前置屏障、`cmd_begin_rendering`、调用 `record_pass`、
    /// `cmd_end_rendering` 及后置 `SHADER_READ_ONLY_OPTIMAL` 屏障。
    #[default]
    HostManaged,
    /// 外部渲染图模式（预留）：宿主跳过托管 `cmd_begin_rendering`/`cmd_end_rendering`，
    /// 将处于 `COLOR_ATTACHMENT_OPTIMAL` 布局的解析颜色与深度附件交由外部引擎自行录制多 Pass，
    /// 结束后由宿主统一转换至 `SHADER_READ_ONLY_OPTIMAL` 供 UI 采样。
    ExternalGraph,
}

/// 嵌入 UI 布局矩形中的自定义 3D 视口渲染 Pass 描述符。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportRenderPassDesc {
    /// 视口唯一标识。
    pub viewport_id: ViewportId,
    /// 请求的多重采样级别（1x 或 4x MSAA）。
    pub sample_count: ViewportMsaa,
    /// 深度缓冲约定模式（Standard 或 Reverse-Z）。
    pub depth_mode: ViewportDepthMode,
    /// 离屏颜色附件色彩空间契约（默认 `SrgbEncodedUnorm8`）。
    pub color_space: ViewportColorSpace,
    /// 渲染目标 Dynamic Rendering 托管模式（默认 `HostManaged`）。
    pub target_mode: RenderTargetMode,
    /// 离屏颜色附件清屏色（RGBA，支持 `alpha = 0.0` 透明合成）。
    pub clear_color: [f32; 4],
    /// 相对物理分辨率的渲染缩放倍率（钳制至 `[0.25, 1.0]`）。
    pub render_scale: f32,
    /// UI 布局分配的屏幕矩形。
    pub bounds: Rect,
    /// 绑定的外部颜色纹理 Bindless 槽位。
    pub bindless_slot: u32,
}

impl ViewportRenderPassDesc {
    /// 按指定 [`ViewportId`] 构造默认视口渲染 Pass 描述符。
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

    /// 返回经过安全钳制后的渲染分辨率缩放倍率。
    #[must_use]
    pub fn clamped_render_scale(&self) -> f32 {
        clamp_render_scale(self.render_scale)
    }
}

/// 暴露给自定义 3D 视口 Pass 生命周期钩子的受控 Vulkan 设备上下文。
///
/// 仅开放创建管线、分配设备显存及加锁一次性命令提交所需的最小安全原语，
/// 严禁裸露图形队列句柄或 Swapchain，确保满足 Vulkan 外部同步契约。
pub struct ViewportDeviceContext<'a> {
    gpu: &'a Gpu,
    /// Vulkan 实例引用。
    pub instance: &'a ash::Instance,
    /// 物理设备句柄。
    pub physical: vk::PhysicalDevice,
    /// Vulkan 逻辑设备引用。
    pub device: &'a ash::Device,
    /// 物理设备属性与限额。
    pub properties: &'a vk::PhysicalDeviceProperties,
    /// 物理设备内存堆与类型属性。
    pub memory_properties: &'a vk::PhysicalDeviceMemoryProperties,
    /// 图形队列族索引。
    pub graphics_queue_family: u32,
    /// 宿主配置的在飞帧数量。
    pub frames_in_flight: usize,
    /// 动态渲染函数表（`vkCmdBeginRendering` / `vkCmdEndRendering`）。
    pub khr_dynamic_rendering: &'a ash::khr::dynamic_rendering::Device,
    /// Synchronization2 函数表（`vkCmdPipelineBarrier2`）。
    pub khr_synchronization2: &'a ash::khr::synchronization2::Device,
    /// 宿主只读 Bindless 描述符集布局（`set = 1, binding = 1`）。
    pub bindless_set_layout: vk::DescriptorSetLayout,
}

impl<'a> ViewportDeviceContext<'a> {
    /// 从内部 [`Gpu`] 与宿主 Bindless 描述符集布局构造受控设备上下文。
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

    /// 按 Vulkan `memory_type_bits` 与目标内存类型查找兼容的内存类型索引。
    #[must_use]
    pub fn memory_type_index_for_bits(&self, bits: u32, kind: MemoryKind) -> Option<u32> {
        self.gpu.memory_type_index_for_bits(bits, kind)
    }

    /// 在宿主命令池锁与图形队列互斥锁保护下执行一次性命令录制、提交与同步等待。
    ///
    /// # Errors
    /// 透传闭包错误或底层 Vulkan 提交错误。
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

/// 当前帧同步代次与宿主只读 Bindless 描述符集视图。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewportFrameInfo {
    /// 单调递增的渲染帧序号（从 `0` 开始）。
    pub frame_index: u64,
    /// 当前在飞帧环形槽位索引（`0..frames_in_flight`）。
    pub frame_slot: usize,
    /// 最近一次已知已完成 GPU 执行的帧代次（驱动外部延迟销毁队列与 Per-Frame Ring）。
    pub completed_generation: u64,
    /// 宿主只读 Bindless 描述符集（绑定 `set = 1, binding = 1` 的 `u_atlas_rgba` 纹理数组）。
    pub bindless_set: vk::DescriptorSet,
}

/// 自定义 3D 视口前置阶段（`pre_render`）录制上下文。
///
/// 该阶段在宿主开启主离屏 Dynamic Rendering Pass 之前执行，命令缓冲区处于 Pass 之外，
/// 允许外部渲染器录制 Shadow Map Pass、Compute 调度、环境预滤波与自定义 `cmd_pipeline_barrier2`。
pub struct ViewportPrePassContext<'a> {
    /// Vulkan 逻辑设备引用。
    pub device: &'a ash::Device,
    /// 当前正在录制的图形命令缓冲区（处于 Dynamic Rendering Pass 之外）。
    pub cmd: vk::CommandBuffer,
    /// 当前离屏渲染目标物理像素尺寸 `(width, height)`。
    pub extent: (u32, u32),
    /// 宿主离屏颜色附件格式。
    pub color_format: vk::Format,
    /// 宿主离屏深度附件格式（`D32_SFLOAT`）。
    pub depth_format: vk::Format,
    /// 实际生效的采样数（若硬件不支持 4x 则已回退至 1x）。
    pub sample_count: ViewportMsaa,
    /// 本帧同步的视口渲染 Pass 描述符。
    pub desc: &'a ViewportRenderPassDesc,
    /// 当前帧同步代次与宿主只读 Bindless 描述符集视图。
    pub frame: ViewportFrameInfo,
    /// 宿主离屏 1x 解析颜色图像句柄。
    pub resolve_image: vk::Image,
    /// 宿主离屏 1x 解析颜色图像视图句柄。
    pub resolve_view: vk::ImageView,
    /// 宿主离屏深度图像句柄。
    pub depth_image: vk::Image,
    /// 宿主离屏深度图像视图句柄。
    pub depth_view: vk::ImageView,
    /// 动态渲染函数表（`vkCmdBeginRendering` / `vkCmdEndRendering`）。
    pub khr_dynamic_rendering: &'a ash::khr::dynamic_rendering::Device,
    /// Synchronization2 函数表（`vkCmdPipelineBarrier2`）。
    pub khr_synchronization2: &'a ash::khr::synchronization2::Device,
    /// 宿主只读 Bindless 描述符集布局。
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

/// 自定义 3D 视口 Pass 录制阶段的 Vulkan 上下文参数。
pub struct ViewportPassContext<'a> {
    /// Vulkan 逻辑设备引用。
    pub device: &'a ash::Device,
    /// 当前正在录制的图形命令缓冲区（`HostManaged` 模式下已处于 Dynamic Rendering Pass 内）。
    pub cmd: vk::CommandBuffer,
    /// 当前离屏渲染目标物理像素尺寸 `(width, height)`。
    pub extent: (u32, u32),
    /// 颜色附件格式（`R8G8B8A8_UNORM`）。
    pub color_format: vk::Format,
    /// 深度附件格式（`D32_SFLOAT`）。
    pub depth_format: vk::Format,
    /// 实际生效的采样数（若硬件不支持 4x 则已回退至 1x）。
    pub sample_count: ViewportMsaa,
    /// 本帧同步的视口渲染 Pass 描述符。
    pub desc: &'a ViewportRenderPassDesc,
    /// 当前帧同步代次与宿主只读 Bindless 描述符集视图。
    pub frame: ViewportFrameInfo,
    /// 宿主离屏 1x 解析颜色图像句柄。
    pub resolve_image: vk::Image,
    /// 宿主离屏 1x 解析颜色图像视图句柄。
    pub resolve_view: vk::ImageView,
    /// 可选 4x MSAA 颜色附件图像句柄（仅 `ViewportMsaa::X4` 时有效）。
    pub msaa_color_image: Option<vk::Image>,
    /// 可选 4x MSAA 颜色附件图像视图句柄（仅 `ViewportMsaa::X4` 时有效）。
    pub msaa_color_view: Option<vk::ImageView>,
    /// 宿主离屏深度图像句柄。
    pub depth_image: vk::Image,
    /// 宿主离屏深度图像视图句柄。
    pub depth_view: vk::ImageView,
    /// 动态渲染函数表（`vkCmdBeginRendering` / `vkCmdEndRendering`）。
    pub khr_dynamic_rendering: &'a ash::khr::dynamic_rendering::Device,
    /// Synchronization2 函数表（`vkCmdPipelineBarrier2`）。
    pub khr_synchronization2: &'a ash::khr::synchronization2::Device,
    /// 宿主只读 Bindless 描述符集布局。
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

/// 嵌入 `unbound-ui` 帧管线的自定义离屏 3D 视口渲染钩子。
pub trait CustomViewportPass: Send + Sync + core::fmt::Debug {
    /// 返回视口唯一标识。
    fn viewport_id(&self) -> ViewportId;

    /// 返回宿主注入的可选调试标签（用于 DevTools VRAM 盘点命名）。
    fn debug_label(&self) -> Option<&str> {
        None
    }

    /// 返回初始或默认渲染 Pass 描述符。
    fn render_pass_desc(&self) -> ViewportRenderPassDesc {
        ViewportRenderPassDesc::new(self.viewport_id())
    }

    /// Pass 挂载至渲染器时触发，用于借助受控设备上下文创建管线与上传初始 GPU 资源。
    ///
    /// # Errors
    /// 当外部渲染器初始化 GPU 资源失败时返回 [`GpuError`]。
    fn on_attach(&mut self, _dev: &ViewportDeviceContext<'_>) -> Result<(), GpuError> {
        Ok(())
    }

    /// Pass 注销、替换、渲染器销毁或设备重建前确定性触发，用于释放外部持有的 Vulkan 资源。
    fn on_detach(&mut self, _dev: &ViewportDeviceContext<'_>) {}

    /// 上报外部渲染器当前占用的 GPU 显存总字节数（将汇总至宿主 VRAM 盘点）。
    fn vram_bytes(&self) -> u64 {
        0
    }

    /// 在宿主开启主离屏 Dynamic Rendering Pass 之前录制前置 Pass、Compute 调度或管线屏障。
    fn pre_render(&mut self, _ctx: &ViewportPrePassContext<'_>) {}

    /// 在离屏 3D 渲染阶段录制自定义绘制命令。
    ///
    /// * 当 `ctx.desc.target_mode` 为 [`RenderTargetMode::HostManaged`] 时，命令缓冲区已处于
    ///   宿主开启的 Dynamic Rendering Pass 内；
    /// * 当 `ctx.desc.target_mode` 为 [`RenderTargetMode::ExternalGraph`] 时，命令缓冲区处于
    ///   Pass 之外，由外部引擎自行起止 Dynamic Rendering 并将结果写入 `ctx.resolve_image`
    ///   （结束时保持 `COLOR_ATTACHMENT_OPTIMAL` 布局，由宿主统一转入 `SHADER_READ_ONLY_OPTIMAL`）。
    fn record_pass(&mut self, ctx: &ViewportPassContext<'_>);
}

/// 离屏 3D 视口颜色目标的 CPU RGBA8 像素回读结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewportReadback {
    /// 图像宽度（像素）。
    pub width: u32,
    /// 图像高度（像素）。
    pub height: u32,
    /// 单行字节步长（紧凑排列为 `width * 4`）。
    pub stride: u32,
    /// 紧凑排列的 RGBA8 像素字节数组。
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
        // `2^32` 在 f32 中等于 `u32::MAX as f32`，必须按 f64 精确拒绝溢出而非静默饱和。
        assert_eq!(
            compute_viewport_physical_extent(4_294_967_296.0, 50.0, 1.0, 1.0),
            None
        );

        let mut desc = ViewportRenderPassDesc::new(ViewportId::new(7));
        desc.render_scale = 0.1;
        assert_eq!(desc.clamped_render_scale(), MIN_VIEWPORT_RENDER_SCALE);
    }
}
