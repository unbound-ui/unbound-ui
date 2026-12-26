#![allow(unsafe_op_in_unsafe_fn)]

use std::collections::HashMap;

use ash::vk;

use crate::capture::DiagnosticViewMode;
use crate::device::{Gpu, GpuError};
use crate::pipeline::DEPTH_FORMAT;
use crate::shader;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticPipelineSet {
    pub overdraw: vk::Pipeline,
    pub wireframe: vk::Pipeline,
    pub clip_bounds: vk::Pipeline,
    pub opaque_core: vk::Pipeline,
}

pub struct DiagnosticPipelines {
    uber_vert: vk::ShaderModule,
    opaque_core_vert: vk::ShaderModule,
    diag_overdraw_frag: vk::ShaderModule,
    diag_wireframe_frag: vk::ShaderModule,
    diag_clip_bounds_frag: vk::ShaderModule,
    diag_opaque_core_frag: vk::ShaderModule,
    by_format: HashMap<(vk::Format, bool), DiagnosticPipelineSet>,
}

impl core::fmt::Debug for DiagnosticPipelines {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DiagnosticPipelines")
            .field("cached_formats", &self.by_format.len())
            .finish_non_exhaustive()
    }
}

#[must_use]
pub const fn mode_requires_diagnostic_pipelines(mode: DiagnosticViewMode) -> bool {
    matches!(
        mode,
        DiagnosticViewMode::Overdraw
            | DiagnosticViewMode::Wireframe
            | DiagnosticViewMode::ClipBounds
            | DiagnosticViewMode::OpaqueCore
    )
}

fn create_shader_module(
    gpu: &Gpu,
    module: shader::ShaderModule,
) -> Result<vk::ShaderModule, GpuError> {
    let words = module
        .words()
        .map_err(|e| GpuError::Allocation(format!("{}: {e}", module.name)))?;
    // SAFETY: `words` 为构建期通过 `spirv-val` 校验的合法 SPIR-V 字流。
    unsafe {
        gpu.device
            .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None)
            .map_err(GpuError::from)
    }
}

impl DiagnosticPipelines {
    pub fn new(
        gpu: &Gpu,
        graphics_layout: vk::PipelineLayout,
        initial_format: Option<vk::Format>,
    ) -> Result<Self, GpuError> {
        let uber_vert = create_shader_module(gpu, shader::uber_vert())?;
        let opaque_core_vert = match create_shader_module(gpu, shader::opaque_core_vert()) {
            Ok(m) => m,
            Err(e) => {
                unsafe { gpu.device.destroy_shader_module(uber_vert, None) };
                return Err(e);
            }
        };
        let diag_overdraw_frag = match create_shader_module(gpu, shader::diag_overdraw_frag()) {
            Ok(m) => m,
            Err(e) => {
                unsafe {
                    gpu.device.destroy_shader_module(opaque_core_vert, None);
                    gpu.device.destroy_shader_module(uber_vert, None);
                }
                return Err(e);
            }
        };
        let diag_wireframe_frag = match create_shader_module(gpu, shader::diag_wireframe_frag()) {
            Ok(m) => m,
            Err(e) => {
                unsafe {
                    gpu.device.destroy_shader_module(diag_overdraw_frag, None);
                    gpu.device.destroy_shader_module(opaque_core_vert, None);
                    gpu.device.destroy_shader_module(uber_vert, None);
                }
                return Err(e);
            }
        };
        let diag_clip_bounds_frag = match create_shader_module(gpu, shader::diag_clip_bounds_frag())
        {
            Ok(m) => m,
            Err(e) => {
                unsafe {
                    gpu.device.destroy_shader_module(diag_wireframe_frag, None);
                    gpu.device.destroy_shader_module(diag_overdraw_frag, None);
                    gpu.device.destroy_shader_module(opaque_core_vert, None);
                    gpu.device.destroy_shader_module(uber_vert, None);
                }
                return Err(e);
            }
        };
        let diag_opaque_core_frag = match create_shader_module(gpu, shader::diag_opaque_core_frag())
        {
            Ok(m) => m,
            Err(e) => {
                unsafe {
                    gpu.device
                        .destroy_shader_module(diag_clip_bounds_frag, None);
                    gpu.device.destroy_shader_module(diag_wireframe_frag, None);
                    gpu.device.destroy_shader_module(diag_overdraw_frag, None);
                    gpu.device.destroy_shader_module(opaque_core_vert, None);
                    gpu.device.destroy_shader_module(uber_vert, None);
                }
                return Err(e);
            }
        };

        let mut this = Self {
            uber_vert,
            opaque_core_vert,
            diag_overdraw_frag,
            diag_wireframe_frag,
            diag_clip_bounds_frag,
            diag_opaque_core_frag,
            by_format: HashMap::new(),
        };

        if let Some(format) = initial_format {
            if let Err(e) = this.ensure_for_format(gpu, graphics_layout, format) {
                unsafe { this.destroy(&gpu.device) };
                return Err(e);
            }
        }
        Ok(this)
    }

    pub fn ensure_for_format(
        &mut self,
        gpu: &Gpu,
        graphics_layout: vk::PipelineLayout,
        format: vk::Format,
    ) -> Result<DiagnosticPipelineSet, GpuError> {
        self.ensure_for_target(gpu, graphics_layout, format, false)
    }

    pub fn ensure_for_target(
        &mut self,
        gpu: &Gpu,
        graphics_layout: vk::PipelineLayout,
        format: vk::Format,
        has_glyph_weight: bool,
    ) -> Result<DiagnosticPipelineSet, GpuError> {
        let key = (format, has_glyph_weight);
        if let Some(&cached) = self.by_format.get(&key) {
            return Ok(cached);
        }
        // SAFETY: 所有着色器模块与布局均存活，且 `gpu.pipeline_cache()` 合法。
        let built = unsafe {
            build_diagnostic_pipelines(
                &gpu.device,
                gpu.pipeline_cache(),
                graphics_layout,
                self.uber_vert,
                self.opaque_core_vert,
                self.diag_overdraw_frag,
                self.diag_wireframe_frag,
                self.diag_clip_bounds_frag,
                self.diag_opaque_core_frag,
                format,
                has_glyph_weight,
            )?
        };
        self.by_format.insert(key, built);
        Ok(built)
    }

    #[must_use]
    pub fn cached_format_count(&self) -> usize {
        self.by_format.len()
    }

    pub unsafe fn destroy(&mut self, device: &ash::Device) {
        for (_, set) in self.by_format.drain() {
            for pipe in [
                set.overdraw,
                set.wireframe,
                set.clip_bounds,
                set.opaque_core,
            ] {
                if pipe != vk::Pipeline::null() {
                    device.destroy_pipeline(pipe, None);
                }
            }
        }
        for module in [
            self.diag_opaque_core_frag,
            self.diag_clip_bounds_frag,
            self.diag_wireframe_frag,
            self.diag_overdraw_frag,
            self.opaque_core_vert,
            self.uber_vert,
        ] {
            if module != vk::ShaderModule::null() {
                device.destroy_shader_module(module, None);
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Vulkan command recording and capture context forward multiple borrowed handles and metadata"
)]
unsafe fn build_diagnostic_pipelines(
    device: &ash::Device,
    cache: vk::PipelineCache,
    layout: vk::PipelineLayout,
    uber_vert: vk::ShaderModule,
    opaque_core_vert: vk::ShaderModule,
    overdraw_frag: vk::ShaderModule,
    wireframe_frag: vk::ShaderModule,
    clip_bounds_frag: vk::ShaderModule,
    opaque_core_frag: vk::ShaderModule,
    color_format: vk::Format,
    has_glyph_weight: bool,
) -> Result<DiagnosticPipelineSet, GpuError> {
    let overdraw = build_single_diag_pipeline(
        device,
        cache,
        layout,
        uber_vert,
        overdraw_frag,
        color_format,
        false,
        vk::BlendFactor::ONE,
        vk::BlendFactor::ONE,
        has_glyph_weight,
    )?;

    let wireframe = match build_single_diag_pipeline(
        device,
        cache,
        layout,
        uber_vert,
        wireframe_frag,
        color_format,
        false,
        vk::BlendFactor::SRC_ALPHA,
        vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
        has_glyph_weight,
    ) {
        Ok(p) => p,
        Err(e) => {
            device.destroy_pipeline(overdraw, None);
            return Err(e);
        }
    };

    let clip_bounds = match build_single_diag_pipeline(
        device,
        cache,
        layout,
        uber_vert,
        clip_bounds_frag,
        color_format,
        false,
        vk::BlendFactor::SRC_ALPHA,
        vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
        has_glyph_weight,
    ) {
        Ok(p) => p,
        Err(e) => {
            device.destroy_pipeline(wireframe, None);
            device.destroy_pipeline(overdraw, None);
            return Err(e);
        }
    };

    let opaque_core = match build_single_diag_pipeline(
        device,
        cache,
        layout,
        opaque_core_vert,
        opaque_core_frag,
        color_format,
        true,
        vk::BlendFactor::SRC_ALPHA,
        vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
        has_glyph_weight,
    ) {
        Ok(p) => p,
        Err(e) => {
            device.destroy_pipeline(clip_bounds, None);
            device.destroy_pipeline(wireframe, None);
            device.destroy_pipeline(overdraw, None);
            return Err(e);
        }
    };

    Ok(DiagnosticPipelineSet {
        overdraw,
        wireframe,
        clip_bounds,
        opaque_core,
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "Vulkan command recording and capture context forward multiple borrowed handles and metadata"
)]
unsafe fn build_single_diag_pipeline(
    device: &ash::Device,
    cache: vk::PipelineCache,
    layout: vk::PipelineLayout,
    vert: vk::ShaderModule,
    frag: vk::ShaderModule,
    color_format: vk::Format,
    depth_write: bool,
    src_factor: vk::BlendFactor,
    dst_factor: vk::BlendFactor,
    has_glyph_weight: bool,
) -> Result<vk::Pipeline, GpuError> {
    let entry = c"main";
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vert)
            .name(entry),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(frag)
            .name(entry),
    ];

    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_STRIP)
        .primitive_restart_enable(false);
    let viewport = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let rasterizer = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0);
    let multisampling = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(depth_write)
        .depth_write_enable(depth_write)
        .depth_compare_op(vk::CompareOp::GREATER_OR_EQUAL);

    let blend_attachments = [
        vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(vk::ColorComponentFlags::RGBA)
            .blend_enable(true)
            .src_color_blend_factor(src_factor)
            .dst_color_blend_factor(dst_factor)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD),
        vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(false)
            .color_write_mask(vk::ColorComponentFlags::empty()),
    ];
    let attachment_count = if has_glyph_weight { 2 } else { 1 };
    let color_blending = vk::PipelineColorBlendStateCreateInfo::default()
        .attachments(&blend_attachments[..attachment_count]);

    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic_state =
        vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

    let color_formats = [color_format, crate::pipeline::GLYPH_WEIGHT_FORMAT];
    let mut rendering_info = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats[..attachment_count])
        .depth_attachment_format(DEPTH_FORMAT);

    let create_info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport)
        .rasterization_state(&rasterizer)
        .multisample_state(&multisampling)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&color_blending)
        .dynamic_state(&dynamic_state)
        .layout(layout)
        .push_next(&mut rendering_info);

    let built = device
        .create_graphics_pipelines(cache, &[create_info], None)
        .map_err(|(_, e)| GpuError::from(e))?;
    Ok(built[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_requires_diagnostic_pipelines_matches_spec() {
        assert!(!mode_requires_diagnostic_pipelines(
            DiagnosticViewMode::Normal
        ));
        assert!(!mode_requires_diagnostic_pipelines(
            DiagnosticViewMode::PassIsolation { pass_index: 0 }
        ));
        assert!(mode_requires_diagnostic_pipelines(
            DiagnosticViewMode::Overdraw
        ));
        assert!(mode_requires_diagnostic_pipelines(
            DiagnosticViewMode::Wireframe
        ));
        assert!(mode_requires_diagnostic_pipelines(
            DiagnosticViewMode::ClipBounds
        ));
        assert!(mode_requires_diagnostic_pipelines(
            DiagnosticViewMode::OpaqueCore
        ));
    }
}
