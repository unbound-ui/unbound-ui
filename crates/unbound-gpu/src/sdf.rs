#![allow(unsafe_op_in_unsafe_fn)]

use ash::vk;

use crate::data::PushConstants;
use crate::device::{Buffer, Gpu, GpuError, MemoryKind};
use crate::pipeline::Pipelines;
use crate::shader;

pub const MAX_TILE: u32 = 512;

pub struct SdfPipeline {
    pipeline: vk::Pipeline,
    pack_pipeline: vk::Pipeline,
    layout: vk::PipelineLayout,
    coverage: Buffer,
    temp: Buffer,
    output: Buffer,
    staging: Buffer,
    timing: Option<crate::timing::TimestampScope>,
    last_ms: f32,
}

impl core::fmt::Debug for SdfPipeline {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SdfPipeline")
            .field("max_tile", &MAX_TILE)
            .finish_non_exhaustive()
    }
}

impl SdfPipeline {
    pub fn new(gpu: &Gpu, pipelines: &Pipelines) -> Result<Self, GpuError> {
        let words = shader::mtsdf()
            .words()
            .map_err(|e| GpuError::Allocation(e.to_string()))?;
        // SAFETY: SPIR-V 二进制已在构建期校验，且所有对象均由返回的结构体持有。
        unsafe {
            let module = gpu
                .device
                .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None)?;
            let stage = vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::COMPUTE)
                .module(module)
                .name(c"main");
            let pipeline = gpu
                .device
                .create_compute_pipelines(
                    gpu.pipeline_cache(),
                    &[vk::ComputePipelineCreateInfo::default()
                        .stage(stage)
                        .layout(pipelines.compute_layout)],
                    None,
                )
                .map_err(|(_, e)| GpuError::from(e))?[0];
            gpu.device.destroy_shader_module(module, None);

            let texels = u64::from(MAX_TILE) * u64::from(MAX_TILE);
            let bda = vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::TRANSFER_SRC;
            let coverage =
                gpu.create_buffer(texels, bda, MemoryKind::HostVisible, "sdf-coverage")?;
            let temp = gpu.create_buffer(texels * 8, bda, MemoryKind::DeviceLocal, "sdf-temp")?;
            let output = gpu.create_buffer(texels * 4, bda, MemoryKind::DeviceLocal, "sdf-out")?;
            let staging = gpu.create_buffer(
                texels * 4,
                vk::BufferUsageFlags::TRANSFER_DST,
                MemoryKind::HostVisible,
                "sdf-readback",
            )?;
            Ok(Self {
                pipeline,
                pack_pipeline: pipelines.ensure_mtsdf_pack_pipeline(gpu)?,
                layout: pipelines.compute_layout,
                coverage,
                temp,
                output,
                staging,
                timing: None,
                last_ms: 0.0,
            })
        }
    }

    pub fn enable_timing(&mut self, gpu: &Gpu) -> Result<(), GpuError> {
        let scope = crate::timing::TimestampScope::new(gpu, 2)?;
        self.timing = Some(scope);
        Ok(())
    }

    #[must_use]
    pub fn last_gpu_ms(&self) -> f32 {
        self.last_ms
    }

    pub fn generate(
        &mut self,
        gpu: &Gpu,
        coverage: &[u8],
        width: u32,
        height: u32,
        spread: f32,
    ) -> Result<Vec<u8>, GpuError> {
        if width == 0 || height == 0 {
            return Ok(Vec::new());
        }
        if width > MAX_TILE || height > MAX_TILE {
            return Err(GpuError::Allocation(format!(
                "glyph tile {width}x{height} exceeds MAX_TILE {MAX_TILE}"
            )));
        }
        let texels = (width as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| GpuError::Allocation("glyph tile dimensions overflow".into()))?;
        if coverage.len() < texels {
            return Err(GpuError::Allocation("coverage bitmap too small".into()));
        }

        // SAFETY: 缓冲区由本实例独占，且下方阻塞提交结束后设备处于空闲状态。
        unsafe {
            let ptr = self
                .coverage
                .host_ptr(0)
                .ok_or_else(|| GpuError::Allocation("sdf coverage not mapped".into()))?;
            core::ptr::copy_nonoverlapping(coverage.as_ptr(), ptr, texels);

            let cmd = gpu.begin_single_time()?;
            if let Some(scope) = &self.timing {
                scope.reset(gpu)?;
                // SAFETY: 属于本结构体的命令缓冲区。
                scope.write_at(gpu, *cmd, 0, vk::PipelineStageFlags::TOP_OF_PIPE);
            }
            let packed_spread = pack_sdf_spread(spread);
            let base = PushConstants {
                prim_count: width,
                block_count: height,
                digit: packed_spread,
                scratch_bda: self.coverage.address,
                scratch_bda2: self.temp.address,
                scratch_bda3: self.output.address,
                ..Default::default()
            };

            gpu.device
                .cmd_bind_pipeline(*cmd, vk::PipelineBindPoint::COMPUTE, self.pipeline);

            let mut pc = PushConstants { aux: 0, ..base };
            gpu.device.cmd_push_constants(
                *cmd,
                self.layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(&pc),
            );
            gpu.device.cmd_dispatch(*cmd, height, 1, 1);
            self.barrier(gpu, *cmd);

            pc.aux = 1;
            gpu.device.cmd_push_constants(
                *cmd,
                self.layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(&pc),
            );
            gpu.device.cmd_dispatch(*cmd, width, 1, 1);
            self.barrier(gpu, *cmd);

            pc.aux = 2;
            let groups = width
                .checked_mul(height)
                .ok_or_else(|| GpuError::Allocation("glyph tile dispatch overflow".into()))?
                .div_ceil(64);
            gpu.device
                .cmd_bind_pipeline(*cmd, vk::PipelineBindPoint::COMPUTE, self.pack_pipeline);
            gpu.device.cmd_push_constants(
                *cmd,
                self.layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(&pc),
            );
            gpu.device.cmd_dispatch(*cmd, groups, 1, 1);

            let copy_barrier = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COPY)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)];
            gpu.device.cmd_pipeline_barrier2(
                *cmd,
                &vk::DependencyInfo::default().memory_barriers(&copy_barrier),
            );
            gpu.device.cmd_copy_buffer(
                *cmd,
                self.output.raw,
                self.staging.raw,
                &[vk::BufferCopy::default().size(texels as u64 * 4)],
            );
            if let Some(scope) = &self.timing {
                // SAFETY: 属于本结构体的命令缓冲区。
                scope.write_at(gpu, *cmd, 1, vk::PipelineStageFlags::BOTTOM_OF_PIPE);
            }
            gpu.end_single_time(cmd)?;

            let mut out = vec![0u8; texels * 4];
            core::ptr::copy_nonoverlapping(self.staging.mapped, out.as_mut_ptr(), texels * 4);
            if let Some(scope) = &mut self.timing {
                scope.read(gpu)?;
                self.last_ms = scope.elapsed_ms(0, 1).unwrap_or(0.0);
            }
            Ok(out)
        }
    }

    fn barrier(&self, gpu: &Gpu, cmd: vk::CommandBuffer) {
        let barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE)];
        // SAFETY: 向自有命令缓冲区录制命令。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().memory_barriers(&barrier),
            );
        }
    }

    pub unsafe fn destroy(&self, gpu: &Gpu) {
        if let Some(scope) = &self.timing {
            scope.destroy(gpu);
        }
        gpu.device.destroy_pipeline(self.pipeline, None);
        for b in [&self.coverage, &self.temp, &self.output, &self.staging] {
            gpu.destroy_buffer(b);
        }
    }
}

#[inline]
#[must_use]
pub(crate) fn pack_sdf_spread(spread: f32) -> u32 {
    let sanitized = if spread.is_finite() {
        spread.clamp(0.25, 64.0)
    } else {
        4.0
    };
    (sanitized * 256.0).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::gpu_test_guard;

    #[test]
    fn a_glyph_tile_becomes_a_distance_field_in_time() {
        let _guard = gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let pipelines = Pipelines::new(&gpu).expect("pipelines");
        let mut sdf = SdfPipeline::new(&gpu, &pipelines).expect("sdf pipeline");
        sdf.enable_timing(&gpu).expect("timing");

        const TILE: usize = 64;
        let mut coverage = vec![0u8; TILE * TILE];
        for y in 0..TILE {
            for x in 0..TILE {
                let dx = x as f32 - 32.0;
                let dy = y as f32 - 30.0;
                if dx * dx + dy * dy < 20.0 * 20.0 {
                    coverage[y * TILE + x] = 255;
                }
            }
        }
        sdf.generate(&gpu, &coverage, TILE as u32, TILE as u32, 4.0)
            .expect("generate");

        let mut samples = Vec::new();
        for _ in 0..20 {
            sdf.generate(&gpu, &coverage, TILE as u32, TILE as u32, 4.0)
                .expect("generate");
            samples.push(sdf.last_gpu_ms());
        }
        samples.sort_by(|a, b| a.total_cmp(b));
        let median = samples[samples.len() / 2];
        let best = samples[0];
        eprintln!("MTSDF {TILE}x{TILE}: {median:.4} ms median, {best:.4} ms best on the GPU");
        if !gpu.is_software_rasterizer() {
            const DESIGN_BUDGET_MS: f32 = 0.05;
            const HARDWARE_ALLOWANCE: f32 = 1.5;
            assert!(
                best <= DESIGN_BUDGET_MS * HARDWARE_ALLOWANCE,
                "the distance field took {best:.4} ms at best ({median:.4} ms median), the guard is {:.3} ms",
                DESIGN_BUDGET_MS * HARDWARE_ALLOWANCE
            );
        }
    }

    #[test]
    fn gpu_field_matches_the_expected_sign_and_edge() {
        let _guard = gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let pipelines = Pipelines::new(&gpu).expect("pipelines");
        let mut sdf = SdfPipeline::new(&gpu, &pipelines).expect("sdf pipeline");

        let mut coverage = vec![0u8; 16 * 16];
        for y in 4..12 {
            for x in 4..12 {
                coverage[y * 16 + x] = 255;
            }
        }
        let field = sdf
            .generate(&gpu, &coverage, 16, 16, 4.0)
            .expect("generate");
        assert_eq!(field.len(), 16 * 16 * 4);

        let sample = |x: usize, y: usize| field[(y * 16 + x) * 4] as f32 / 255.0;
        assert!(sample(8, 8) > 0.9, "centre = {}", sample(8, 8));
        assert!(sample(0, 0) < 0.1, "corner = {}", sample(0, 0));
        let edge = sample(3, 8);
        assert!((0.25..0.5).contains(&edge), "edge = {edge}");
        assert_eq!(field[(8 * 16 + 8) * 4 + 3], 255);
        assert_eq!(field[3], 0);

        // SAFETY: 无在飞任务。
        unsafe {
            sdf.destroy(&gpu);
            pipelines.destroy(&gpu);
        }
        gpu.destroy();
    }

    #[test]
    fn oversized_tile_is_rejected() {
        let _guard = gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let pipelines = Pipelines::new(&gpu).expect("pipelines");
        let mut sdf = SdfPipeline::new(&gpu, &pipelines).expect("sdf pipeline");
        let cov = vec![0u8; 1024];
        assert!(sdf.generate(&gpu, &cov, MAX_TILE + 1, 1, 4.0).is_err());
        // SAFETY: 无在飞任务。
        unsafe {
            sdf.destroy(&gpu);
            pipelines.destroy(&gpu);
        }
        gpu.destroy();
    }

    #[test]
    fn pack_sdf_spread_clamps_and_sanitizes_non_finite_values() {
        assert_eq!(pack_sdf_spread(4.0), 1024);
        assert_eq!(pack_sdf_spread(0.0), 64);
        assert_eq!(pack_sdf_spread(-10.0), 64);
        assert_eq!(pack_sdf_spread(999.0), 16_384);
        assert_eq!(pack_sdf_spread(f32::NAN), 1024);
        assert_eq!(pack_sdf_spread(f32::INFINITY), 1024);
        assert_eq!(pack_sdf_spread(f32::NEG_INFINITY), 1024);
    }
}
