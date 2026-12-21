//! 实时动效（LiveMotion）全屏程序化 Vulkan 渲染管线。
//!
//! 复用 `backdrop.vert` 全屏三角形顶点着色器与 `live_motion.frag` 片元着色器，
//! 通过 48 字节 Push Constants 驱动全部 10 款预设：零顶点缓冲、零描述符集、零每帧缓冲分配，
//! 并以线性预乘 Alpha 混合叠加于底层 DWM 后景材质之上、业务 UI 之下。

use ash::vk;

use crate::device::{Gpu, GpuError};
use crate::shader;

/// 状态位：当前为深色主题。
pub const LIVE_MOTION_FLAG_DARK: u32 = 1 << 0;
/// 状态位：启用 3D 透视维度（仅支持 3D 的预设生效）。
pub const LIVE_MOTION_FLAG_3D: u32 = 1 << 1;
/// 状态位：启用 3D 缓慢旋转（仅 `LIVE_MOTION_FLAG_3D` 同时置位时生效）。
pub const LIVE_MOTION_FLAG_ROTATE_3D: u32 = 1 << 2;
/// 状态位：同步当前主题强调色。
pub const LIVE_MOTION_FLAG_SYNC_ACCENT: u32 = 1 << 3;
/// 状态位：当前为高对比度主题。
pub const LIVE_MOTION_FLAG_HIGH_CONTRAST: u32 = 1 << 4;

/// `LiveMotion` 全屏三角形片元着色器 Push Constants（严格 48 字节，`<= 128` 字节）。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct LiveMotionPushConstants {
    /// 目标视口物理像素尺寸 `(width, height)`。
    pub resolution: [f32; 2],
    /// 连续动效相位秒数（已由 `LiveMotionClock` 完成速率与失焦放慢积分）。
    pub phase: f32,
    /// 叠加层总体不透明度 `[0.0, 1.0]`。
    pub opacity: f32,
    /// 可读性压暗遮罩强度 `[0.0, 1.0]`。
    pub scrim: f32,
    /// 预设编号 `0..=9`。
    pub preset_id: u32,
    /// 画面密度档位：`0 = Simple`, `1 = Medium`, `2 = Dense`, `3 = UltraDense`。
    pub density_level: u32,
    /// 色调模式：`0 = MutedAccent`, `1 = EditorialDual`, `2 = SwissMono`。
    pub color_tone: u32,
    /// 主题强调色归一化 sRGB `[r, g, b]`。
    pub accent_rgb: [f32; 3],
    /// 状态位掩码（`LIVE_MOTION_FLAG_*`）。
    pub flags: u32,
}

const _: () = {
    assert!(core::mem::size_of::<LiveMotionPushConstants>() == 48);
    assert!(core::mem::size_of::<LiveMotionPushConstants>() <= 128);
    assert!(core::mem::align_of::<LiveMotionPushConstants>() == 4);
};

impl LiveMotionPushConstants {
    /// 将 10 款内置预设字符串 ID 映射为着色器 `preset_id`（未知回退 `0 = vector_field`）。
    #[must_use]
    pub fn preset_index(preset_id: &str) -> u32 {
        match preset_id {
            "vector_field" => 0,
            "neural_topology" => 1,
            "latent_manifold" => 2,
            "attention_matrix" => 3,
            "dot_matrix" => 4,
            "topo_contours" => 5,
            "fluid_mesh" => 6,
            "silk_ribbons" => 7,
            "prism_facets" => 8,
            "ambient_drift" => 9,
            _ => 0,
        }
    }

    /// 零拷贝视图，供 `vkCmdPushConstants` 直接提交。
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: `LiveMotionPushConstants` 为 `#[repr(C)]` POD 结构体，无填充字节，
        // 生命周期严格绑定于 `&self`。
        unsafe {
            core::slice::from_raw_parts(
                (self as *const Self).cast::<u8>(),
                core::mem::size_of::<Self>(),
            )
        }
    }
}

/// 缓存管线格式键。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct PipelineKey {
    color_format: vk::Format,
    depth_format: vk::Format,
    has_glyph_weight: bool,
}

/// 轻量级 `LiveMotion` 全屏三角形 Vulkan 渲染管线（零描述符集、零顶点缓冲）。
#[derive(Debug)]
pub struct LiveMotionPipeline {
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    key: Option<PipelineKey>,
}

impl Default for LiveMotionPipeline {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveMotionPipeline {
    /// 创建未编译管线的占位实例（首次渲染 `LiveMotion` 时按实际附件格式懒编译）。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            key: None,
        }
    }

    /// 确保当前管线与目标附件格式、字形权重 MRT 数量匹配。
    ///
    /// # Safety
    /// 调用方须确保替换旧管线时不存在正在使用该管线的在飞命令缓冲（或已同步空闲）。
    pub unsafe fn ensure_pipeline(
        &mut self,
        gpu: &Gpu,
        cache: vk::PipelineCache,
        color_format: vk::Format,
        depth_format: vk::Format,
        has_glyph_weight: bool,
    ) -> Result<(), GpuError> {
        let wanted = PipelineKey {
            color_format,
            depth_format,
            has_glyph_weight,
        };
        if self.pipeline != vk::Pipeline::null() && self.key == Some(wanted) {
            return Ok(());
        }

        // 先销毁旧管线再按新格式重建。
        unsafe {
            self.destroy(gpu);
        }

        let device = &gpu.device;
        let push_ranges = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)
            .offset(0)
            .size(core::mem::size_of::<LiveMotionPushConstants>() as u32)];
        let layout = unsafe {
            device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default().push_constant_ranges(&push_ranges),
                None,
            )?
        };

        let vert_words = match shader::backdrop_vert().words() {
            Ok(w) => w,
            Err(e) => {
                unsafe { device.destroy_pipeline_layout(layout, None) };
                return Err(GpuError::Allocation(e.to_string()));
            }
        };
        let frag_words = match shader::live_motion_frag().words() {
            Ok(w) => w,
            Err(e) => {
                unsafe { device.destroy_pipeline_layout(layout, None) };
                return Err(GpuError::Allocation(e.to_string()));
            }
        };

        let vert_module = match unsafe {
            device.create_shader_module(
                &vk::ShaderModuleCreateInfo::default().code(&vert_words),
                None,
            )
        } {
            Ok(m) => m,
            Err(e) => {
                unsafe { device.destroy_pipeline_layout(layout, None) };
                return Err(GpuError::from(e));
            }
        };
        let frag_module = match unsafe {
            device.create_shader_module(
                &vk::ShaderModuleCreateInfo::default().code(&frag_words),
                None,
            )
        } {
            Ok(m) => m,
            Err(e) => {
                unsafe {
                    device.destroy_shader_module(vert_module, None);
                    device.destroy_pipeline_layout(layout, None);
                }
                return Err(GpuError::from(e));
            }
        };

        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(vert_module)
                .name(c"main"),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(frag_module)
                .name(c"main"),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport_state = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(false)
            .depth_write_enable(false);

        // 线性预乘 Alpha 混合（直接叠加于 DWM 透明后景或主题底板之上）。
        let color_blend_attachments = [
            vk::PipelineColorBlendAttachmentState::default()
                .blend_enable(true)
                .src_color_blend_factor(vk::BlendFactor::ONE)
                .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .color_blend_op(vk::BlendOp::ADD)
                .src_alpha_blend_factor(vk::BlendFactor::ONE)
                .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .alpha_blend_op(vk::BlendOp::ADD)
                .color_write_mask(vk::ColorComponentFlags::RGBA),
            vk::PipelineColorBlendAttachmentState::default()
                .blend_enable(false)
                .color_write_mask(vk::ColorComponentFlags::empty()),
        ];
        let attachment_count = if has_glyph_weight { 2 } else { 1 };
        let color_blend = vk::PipelineColorBlendStateCreateInfo::default()
            .logic_op_enable(false)
            .attachments(&color_blend_attachments[..attachment_count]);

        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

        let color_formats = [color_format, vk::Format::R8_UNORM];
        let mut rendering = vk::PipelineRenderingCreateInfo::default()
            .color_attachment_formats(&color_formats[..attachment_count])
            .depth_attachment_format(depth_format);

        let create_result = unsafe {
            device.create_graphics_pipelines(
                cache,
                &[vk::GraphicsPipelineCreateInfo::default()
                    .stages(&stages)
                    .vertex_input_state(&vertex_input)
                    .input_assembly_state(&input_assembly)
                    .viewport_state(&viewport_state)
                    .rasterization_state(&raster)
                    .multisample_state(&multisample)
                    .depth_stencil_state(&depth_stencil)
                    .color_blend_state(&color_blend)
                    .dynamic_state(&dynamic)
                    .layout(layout)
                    .push_next(&mut rendering)],
                None,
            )
        };

        unsafe {
            device.destroy_shader_module(vert_module, None);
            device.destroy_shader_module(frag_module, None);
        }

        match create_result {
            Ok(pipelines) => {
                self.layout = layout;
                self.pipeline = pipelines[0];
                self.key = Some(wanted);
                Ok(())
            }
            Err((_, e)) => {
                unsafe { device.destroy_pipeline_layout(layout, None) };
                Err(GpuError::from(e))
            }
        }
    }

    /// 在已开启的动态渲染 Pass 内录制单次全屏三角形绘制（零顶点缓冲、零描述符集）。
    ///
    /// # Safety
    /// 调用方须确保 `cmd` 处于活跃动态渲染 Pass 内，且已调用 [`Self::ensure_pipeline`]。
    pub unsafe fn record(
        &self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        extent: vk::Extent2D,
        pc: &LiveMotionPushConstants,
    ) {
        if self.pipeline == vk::Pipeline::null() || extent.width == 0 || extent.height == 0 {
            return;
        }
        let device = &gpu.device;
        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: extent.width as f32,
            height: extent.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let scissor = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent,
        };
        unsafe {
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
            device.cmd_set_viewport(cmd, 0, &[viewport]);
            device.cmd_set_scissor(cmd, 0, &[scissor]);
            device.cmd_push_constants(
                cmd,
                self.layout,
                vk::ShaderStageFlags::FRAGMENT,
                0,
                pc.as_bytes(),
            );
            device.cmd_draw(cmd, 3, 1, 0, 0);
        }
    }

    /// 销毁管线与管线布局。
    ///
    /// # Safety
    /// 调用方须确保设备空闲或已无在飞命令缓冲引用该管线。
    pub unsafe fn destroy(&mut self, gpu: &Gpu) {
        let device = &gpu.device;
        unsafe {
            if self.pipeline != vk::Pipeline::null() {
                device.destroy_pipeline(self.pipeline, None);
                self.pipeline = vk::Pipeline::null();
            }
            if self.layout != vk::PipelineLayout::null() {
                device.destroy_pipeline_layout(self.layout, None);
                self.layout = vk::PipelineLayout::null();
            }
        }
        self.key = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_constants_layout_is_compact_and_aligned() {
        assert_eq!(core::mem::size_of::<LiveMotionPushConstants>(), 48);
        assert!(core::mem::size_of::<LiveMotionPushConstants>() <= 128);
        assert_eq!(
            core::mem::offset_of!(LiveMotionPushConstants, resolution),
            0
        );
        assert_eq!(core::mem::offset_of!(LiveMotionPushConstants, phase), 8);
        assert_eq!(core::mem::offset_of!(LiveMotionPushConstants, opacity), 12);
        assert_eq!(core::mem::offset_of!(LiveMotionPushConstants, scrim), 16);
        assert_eq!(
            core::mem::offset_of!(LiveMotionPushConstants, preset_id),
            20
        );
        assert_eq!(
            core::mem::offset_of!(LiveMotionPushConstants, density_level),
            24
        );
        assert_eq!(
            core::mem::offset_of!(LiveMotionPushConstants, color_tone),
            28
        );
        assert_eq!(
            core::mem::offset_of!(LiveMotionPushConstants, accent_rgb),
            32
        );
        assert_eq!(core::mem::offset_of!(LiveMotionPushConstants, flags), 44);
    }

    #[test]
    fn all_ten_preset_ids_map_uniquely() {
        let ids = [
            "vector_field",
            "neural_topology",
            "latent_manifold",
            "attention_matrix",
            "dot_matrix",
            "topo_contours",
            "fluid_mesh",
            "silk_ribbons",
            "prism_facets",
            "ambient_drift",
        ];
        for (expected, id) in ids.iter().enumerate() {
            assert_eq!(LiveMotionPushConstants::preset_index(id), expected as u32);
        }
        assert_eq!(LiveMotionPushConstants::preset_index("unknown"), 0);
    }

    #[test]
    fn live_motion_shader_spirv_is_valid_and_non_empty() {
        let module = shader::live_motion_frag();
        assert!(module.magic_ok());
        assert!(module.spirv.len() > 1024);
        assert!(module.words().is_ok());
    }
}
