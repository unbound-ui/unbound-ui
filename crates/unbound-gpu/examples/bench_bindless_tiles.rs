use std::collections::VecDeque;
use std::time::Instant;

use ash::vk;
use unbound_gpu::pipeline::{EXTERNAL_TEXTURE_SLOTS, ExternalTextureSlots, Pipelines};
use unbound_gpu::{Buffer, Gpu, GpuConfig, GpuError, MemoryKind, TestGpuMode, TimestampScope};

const TILE_DIM: u32 = 512;
const TILE_BYTES: usize = (TILE_DIM as usize) * (TILE_DIM as usize) * 4;
const FRAMES_IN_FLIGHT: usize = 2;
const COLD_START_TILES: usize = 64;
const COLD_START_ITERS: usize = 5;
const STREAM_RESIDENT_TILES: usize = 64;
const STREAM_WARMUP_FRAMES: usize = 10;
const STREAM_MEASURE_FRAMES: usize = 200;
const STEADY_RESIDENT_TILES: usize = 256;

#[inline]
const fn align_up(value: u64, align: u64) -> u64 {
    let a = if align == 0 { 1 } else { align };
    let rem = value % a;
    if rem == 0 { value } else { value + (a - rem) }
}

struct ManagedImage {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    allocation_size: u64,
    bindless_slot: u32,
    layout: vk::ImageLayout,
}

impl ManagedImage {
    fn create(gpu: &Gpu, width: u32, height: u32, bindless_slot: u32) -> Result<Self, GpuError> {
        unsafe {
            let device = &gpu.device;
            let image = device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(vk::Format::R8G8B8A8_UNORM)
                        .extent(vk::Extent3D {
                            width,
                            height,
                            depth: 1,
                        })
                        .mip_levels(1)
                        .array_layers(1)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
                        .initial_layout(vk::ImageLayout::UNDEFINED),
                    None,
                )
                .map_err(GpuError::from)?;

            let req = device.get_image_memory_requirements(image);
            let Some(type_index) =
                gpu.memory_type_index_for_bits(req.memory_type_bits, MemoryKind::DeviceLocal)
            else {
                device.destroy_image(image, None);
                return Err(GpuError::Allocation(
                    "no DeviceLocal memory type for tile image".into(),
                ));
            };

            let memory = match device.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(req.size)
                    .memory_type_index(type_index),
                None,
            ) {
                Ok(mem) => mem,
                Err(e) => {
                    device.destroy_image(image, None);
                    return Err(GpuError::from(e));
                }
            };

            if let Err(e) = device.bind_image_memory(image, memory, 0) {
                device.destroy_image(image, None);
                device.free_memory(memory, None);
                return Err(GpuError::from(e));
            }

            let view = match device.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(vk::Format::R8G8B8A8_UNORM)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    ),
                None,
            ) {
                Ok(v) => v,
                Err(e) => {
                    device.destroy_image(image, None);
                    device.free_memory(memory, None);
                    return Err(GpuError::from(e));
                }
            };

            Ok(Self {
                image,
                memory,
                view,
                allocation_size: req.size,
                bindless_slot,
                layout: vk::ImageLayout::UNDEFINED,
            })
        }
    }

    unsafe fn destroy(self, gpu: &Gpu) {
        unsafe {
            gpu.device.destroy_image_view(self.view, None);
            gpu.device.destroy_image(self.image, None);
            gpu.device.free_memory(self.memory, None);
        }
    }
}

struct BenchFrameSlot {
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    staging: Buffer,
    timestamp: TimestampScope,
    submitted: bool,
}

struct BenchHarness {
    cmd_pool: vk::CommandPool,
    slots: Vec<BenchFrameSlot>,
    copy_align: u64,
    tile_payload: Vec<u8>,
}

impl BenchHarness {
    fn new(gpu: &Gpu, staging_bytes_per_slot: u64) -> Result<Self, GpuError> {
        let cmd_pool = unsafe {
            gpu.device
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(gpu.families.graphics)
                        .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                    None,
                )
                .map_err(GpuError::from)?
        };
        let cmds = unsafe {
            gpu.device
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(cmd_pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(FRAMES_IN_FLIGHT as u32),
                )
                .map_err(GpuError::from)?
        };

        let mut slots = Vec::with_capacity(FRAMES_IN_FLIGHT);
        for &cmd in &cmds {
            let fence = unsafe {
                gpu.device
                    .create_fence(
                        &vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED),
                        None,
                    )
                    .map_err(GpuError::from)?
            };
            let staging = gpu.create_buffer(
                staging_bytes_per_slot,
                vk::BufferUsageFlags::TRANSFER_SRC,
                MemoryKind::HostVisible,
                "bench-tile-staging",
            )?;
            let timestamp = TimestampScope::new(gpu, 2)?;
            slots.push(BenchFrameSlot {
                cmd,
                fence,
                staging,
                timestamp,
                submitted: false,
            });
        }

        let mut tile_payload = vec![0u8; TILE_BYTES];
        for (i, b) in tile_payload.iter_mut().enumerate() {
            *b = ((i.wrapping_mul(31).wrapping_add(17)) & 0xFF) as u8;
        }

        let copy_align = gpu
            .properties
            .limits
            .optimal_buffer_copy_offset_alignment
            .max(16);

        Ok(Self {
            cmd_pool,
            slots,
            copy_align,
            tile_payload,
        })
    }

    fn wait_slot(&mut self, gpu: &Gpu, slot_idx: usize) -> Result<Option<f64>, GpuError> {
        let slot = &mut self.slots[slot_idx];
        unsafe {
            gpu.device
                .wait_for_fences(&[slot.fence], true, u64::MAX)
                .map_err(GpuError::from)?
        };
        let gpu_ms = if slot.submitted {
            slot.submitted = false;
            slot.timestamp.read(gpu)?;
            slot.timestamp.elapsed_ms(0, 1).map(f64::from)
        } else {
            None
        };
        Ok(gpu_ms)
    }

    fn drain_all(
        &mut self,
        gpu: &Gpu,
        gpu_samples: &mut Vec<f64>,
        record: bool,
    ) -> Result<(), GpuError> {
        for idx in 0..self.slots.len() {
            if let Some(ms) = self.wait_slot(gpu, idx)? {
                if record {
                    gpu_samples.push(ms);
                }
            }
        }
        Ok(())
    }

    unsafe fn destroy(self, gpu: &Gpu) {
        gpu.wait_idle();
        for slot in self.slots {
            slot.timestamp.destroy(gpu);
            unsafe {
                gpu.destroy_buffer(&slot.staging);
                gpu.device.destroy_fence(slot.fence, None);
            }
        }
        unsafe {
            gpu.device.destroy_command_pool(self.cmd_pool, None);
        }
    }
}

struct CopyItem {
    image: vk::Image,
    old_layout: vk::ImageLayout,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

fn record_and_submit_copies(
    gpu: &Gpu,
    harness: &mut BenchHarness,
    slot_idx: usize,
    copies: &[CopyItem],
) -> Result<(), GpuError> {
    let copy_align = harness.copy_align;
    let payload = &harness.tile_payload;
    let slot = &mut harness.slots[slot_idx];

    let mut cursor: u64 = 0;
    let mut offsets: Vec<u64> = Vec::with_capacity(copies.len());
    unsafe {
        for _ in copies {
            let off = align_up(cursor, copy_align);
            let ptr = slot
                .staging
                .host_ptr(off)
                .ok_or_else(|| GpuError::Allocation("staging not mapped".into()))?;
            core::ptr::copy_nonoverlapping(payload.as_ptr(), ptr, payload.len());
            offsets.push(off);
            cursor = off + payload.len() as u64;
        }
        gpu.flush(&slot.staging, 0, cursor);
    }

    unsafe {
        gpu.device
            .reset_fences(&[slot.fence])
            .map_err(GpuError::from)?;
        gpu.device
            .reset_command_buffer(slot.cmd, vk::CommandBufferResetFlags::empty())
            .map_err(GpuError::from)?;
        gpu.device
            .begin_command_buffer(
                slot.cmd,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
            .map_err(GpuError::from)?;

        if gpu.features.host_query_reset {
            slot.timestamp.reset(gpu)?;
        } else {
            slot.timestamp.reset_in_command_buffer(gpu, slot.cmd);
        }
        slot.timestamp
            .write_at(gpu, slot.cmd, 0, vk::PipelineStageFlags::TOP_OF_PIPE);

        let mut unique_images: Vec<(vk::Image, vk::ImageLayout)> = Vec::new();
        let mut copy_groups: Vec<(vk::Image, Vec<vk::BufferImageCopy>)> = Vec::new();

        for (item, &offset) in copies.iter().zip(offsets.iter()) {
            if !unique_images.iter().any(|(img, _)| *img == item.image) {
                unique_images.push((item.image, item.old_layout));
            }
            let region = vk::BufferImageCopy::default()
                .buffer_offset(offset)
                .buffer_row_length(0)
                .buffer_image_height(0)
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .mip_level(0)
                        .base_array_layer(0)
                        .layer_count(1),
                )
                .image_offset(vk::Offset3D {
                    x: item.x,
                    y: item.y,
                    z: 0,
                })
                .image_extent(vk::Extent3D {
                    width: item.width,
                    height: item.height,
                    depth: 1,
                });
            if let Some((_, regions)) = copy_groups.iter_mut().find(|(img, _)| *img == item.image) {
                regions.push(region);
            } else {
                copy_groups.push((item.image, vec![region]));
            }
        }

        let pre_barriers: Vec<vk::ImageMemoryBarrier2<'_>> = unique_images
            .iter()
            .map(|&(image, old_layout)| {
                let (src_stage, src_access) = if old_layout == vk::ImageLayout::UNDEFINED {
                    (vk::PipelineStageFlags2::TOP_OF_PIPE, vk::AccessFlags2::NONE)
                } else {
                    (
                        vk::PipelineStageFlags2::FRAGMENT_SHADER,
                        vk::AccessFlags2::SHADER_SAMPLED_READ,
                    )
                };
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(src_stage)
                    .src_access_mask(src_access)
                    .dst_stage_mask(vk::PipelineStageFlags2::COPY)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .old_layout(old_layout)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .image(image)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    )
            })
            .collect();

        gpu.device.cmd_pipeline_barrier2(
            slot.cmd,
            &vk::DependencyInfo::default().image_memory_barriers(&pre_barriers),
        );

        for (image, regions) in &copy_groups {
            gpu.device.cmd_copy_buffer_to_image(
                slot.cmd,
                slot.staging.raw,
                *image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                regions,
            );
        }

        let post_barriers: Vec<vk::ImageMemoryBarrier2<'_>> = unique_images
            .iter()
            .map(|&(image, _)| {
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COPY)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(image)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    )
            })
            .collect();

        gpu.device.cmd_pipeline_barrier2(
            slot.cmd,
            &vk::DependencyInfo::default().image_memory_barriers(&post_barriers),
        );

        slot.timestamp
            .write_at(gpu, slot.cmd, 1, vk::PipelineStageFlags::BOTTOM_OF_PIPE);

        gpu.device
            .end_command_buffer(slot.cmd)
            .map_err(GpuError::from)?;

        let cmds = [slot.cmd];
        let submit = vk::SubmitInfo::default().command_buffers(&cmds);
        gpu.submit_graphics_queue(&[submit], slot.fence)?;
        slot.submitted = true;
    }

    Ok(())
}

#[derive(Debug, Clone)]
struct Stats {
    mean: f64,
    p95: f64,
    p99: f64,
    max: f64,
}

fn compute_stats(samples: &[f64]) -> Stats {
    if samples.is_empty() {
        return Stats {
            mean: 0.0,
            p95: 0.0,
            p99: 0.0,
            max: 0.0,
        };
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
    let pct = |p: f64| -> f64 {
        let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
        sorted[idx.min(sorted.len() - 1)]
    };
    Stats {
        mean,
        p95: pct(0.95),
        p99: pct(0.99),
        max: *sorted.last().unwrap_or(&0.0),
    }
}

struct ColdStartResult {
    label: &'static str,
    create_ms: f64,
    upload_cpu_ms: f64,
    gpu_ms: f64,
    total_ms: f64,
    throughput_gbps: f64,
    gpu_bw_gbps: f64,
    alloc_count: usize,
    bindless_slots: usize,
}

fn run_cold_start_atlas(
    gpu: &Gpu,
    pipelines: &Pipelines,
    harness: &mut BenchHarness,
    page_dim: u32,
    label: &'static str,
) -> Result<ColdStartResult, GpuError> {
    let tiles_per_side = (page_dim / TILE_DIM) as usize;
    let tiles_per_page = tiles_per_side * tiles_per_side;
    let page_count = COLD_START_TILES.div_ceil(tiles_per_page);

    let mut create_samples = Vec::new();
    let mut upload_cpu_samples = Vec::new();
    let mut gpu_samples = Vec::new();
    let mut total_samples = Vec::new();

    for iter in 0..=COLD_START_ITERS {
        let mut ext_slots = ExternalTextureSlots::new();
        gpu.wait_idle();

        let t0 = Instant::now();
        let mut pages = Vec::with_capacity(page_count);
        for _ in 0..page_count {
            let slot = ext_slots.allocate().unwrap();
            let img = ManagedImage::create(gpu, page_dim, page_dim, slot)?;
            pipelines.bind_external_texture(gpu, slot, img.view, pipelines.sampler)?;
            pages.push(img);
        }
        let t_create = t0.elapsed().as_secs_f64() * 1000.0;

        let t_up0 = Instant::now();
        let mut copies = Vec::with_capacity(COLD_START_TILES);
        for tile_idx in 0..COLD_START_TILES {
            let page_idx = tile_idx / tiles_per_page;
            let cell = tile_idx % tiles_per_page;
            let gx = (cell % tiles_per_side) as i32 * TILE_DIM as i32;
            let gy = (cell / tiles_per_side) as i32 * TILE_DIM as i32;
            copies.push(CopyItem {
                image: pages[page_idx].image,
                old_layout: pages[page_idx].layout,
                x: gx,
                y: gy,
                width: TILE_DIM,
                height: TILE_DIM,
            });
        }
        harness.wait_slot(gpu, 0)?;
        record_and_submit_copies(gpu, harness, 0, &copies)?;
        let t_up_cpu = t_up0.elapsed().as_secs_f64() * 1000.0;

        let gpu_ms = harness.wait_slot(gpu, 0)?.unwrap_or(0.0);
        let t_total = t0.elapsed().as_secs_f64() * 1000.0;

        for p in &mut pages {
            p.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        }
        for p in pages {
            let s = p.bindless_slot;
            pipelines.unbind_external_texture(gpu, s)?;
            unsafe { p.destroy(gpu) };
            ext_slots.release(s);
        }

        if iter > 0 {
            create_samples.push(t_create);
            upload_cpu_samples.push(t_up_cpu);
            gpu_samples.push(gpu_ms);
            total_samples.push(t_total);
        }
    }

    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let total_ms = mean(&total_samples);
    let gpu_ms = mean(&gpu_samples);
    let total_gb = (COLD_START_TILES * TILE_BYTES) as f64 / (1024.0 * 1024.0 * 1024.0);
    Ok(ColdStartResult {
        label,
        create_ms: mean(&create_samples),
        upload_cpu_ms: mean(&upload_cpu_samples),
        gpu_ms,
        total_ms,
        throughput_gbps: total_gb / (total_ms / 1000.0),
        gpu_bw_gbps: if gpu_ms > 0.0 {
            total_gb / (gpu_ms / 1000.0)
        } else {
            0.0
        },
        alloc_count: page_count,
        bindless_slots: page_count,
    })
}

fn run_cold_start_external(
    gpu: &Gpu,
    pipelines: &Pipelines,
    harness: &mut BenchHarness,
    prewarmed_pool: bool,
    label: &'static str,
) -> Result<ColdStartResult, GpuError> {
    let mut create_samples = Vec::new();
    let mut upload_cpu_samples = Vec::new();
    let mut gpu_samples = Vec::new();
    let mut total_samples = Vec::new();

    for iter in 0..=COLD_START_ITERS {
        let mut ext_slots = ExternalTextureSlots::new();
        gpu.wait_idle();

        let mut images = Vec::with_capacity(COLD_START_TILES);
        let t_create = if prewarmed_pool {
            for _ in 0..COLD_START_TILES {
                let slot = ext_slots.allocate().unwrap();
                let img = ManagedImage::create(gpu, TILE_DIM, TILE_DIM, slot)?;
                pipelines.bind_external_texture(gpu, slot, img.view, pipelines.sampler)?;
                images.push(img);
            }
            0.0
        } else {
            let t0 = Instant::now();
            for _ in 0..COLD_START_TILES {
                let slot = ext_slots.allocate().unwrap();
                let img = ManagedImage::create(gpu, TILE_DIM, TILE_DIM, slot)?;
                pipelines.bind_external_texture(gpu, slot, img.view, pipelines.sampler)?;
                images.push(img);
            }
            t0.elapsed().as_secs_f64() * 1000.0
        };

        let t_start = Instant::now();
        let copies: Vec<CopyItem> = images
            .iter()
            .map(|img| CopyItem {
                image: img.image,
                old_layout: img.layout,
                x: 0,
                y: 0,
                width: TILE_DIM,
                height: TILE_DIM,
            })
            .collect();
        harness.wait_slot(gpu, 0)?;
        record_and_submit_copies(gpu, harness, 0, &copies)?;
        let t_up_cpu = t_start.elapsed().as_secs_f64() * 1000.0;

        let gpu_ms = harness.wait_slot(gpu, 0)?.unwrap_or(0.0);
        let t_total = t_create + t_start.elapsed().as_secs_f64() * 1000.0;

        for img in images {
            let s = img.bindless_slot;
            pipelines.unbind_external_texture(gpu, s)?;
            unsafe { img.destroy(gpu) };
            ext_slots.release(s);
        }

        if iter > 0 {
            create_samples.push(t_create);
            upload_cpu_samples.push(t_up_cpu);
            gpu_samples.push(gpu_ms);
            total_samples.push(t_total);
        }
    }

    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let total_ms = mean(&total_samples);
    let gpu_ms = mean(&gpu_samples);
    let total_gb = (COLD_START_TILES * TILE_BYTES) as f64 / (1024.0 * 1024.0 * 1024.0);
    Ok(ColdStartResult {
        label,
        create_ms: mean(&create_samples),
        upload_cpu_ms: mean(&upload_cpu_samples),
        gpu_ms,
        total_ms,
        throughput_gbps: total_gb / (total_ms / 1000.0),
        gpu_bw_gbps: if gpu_ms > 0.0 {
            total_gb / (gpu_ms / 1000.0)
        } else {
            0.0
        },
        alloc_count: COLD_START_TILES,
        bindless_slots: COLD_START_TILES,
    })
}

struct StreamResult {
    label: &'static str,
    tiles_per_frame: usize,
    cpu_stats: Stats,
    wall_stats: Stats,
    gpu_stats: Stats,
}

fn run_stream_atlas(
    gpu: &Gpu,
    pipelines: &Pipelines,
    harness: &mut BenchHarness,
    page_dim: u32,
    tiles_per_frame: usize,
    label: &'static str,
) -> Result<StreamResult, GpuError> {
    let tiles_per_side = (page_dim / TILE_DIM) as usize;
    let tiles_per_page = tiles_per_side * tiles_per_side;
    let page_count = STREAM_RESIDENT_TILES.div_ceil(tiles_per_page);

    let mut ext_slots = ExternalTextureSlots::new();
    let mut pages = Vec::with_capacity(page_count);
    for _ in 0..page_count {
        let slot = ext_slots.allocate().unwrap();
        let img = ManagedImage::create(gpu, page_dim, page_dim, slot)?;
        pipelines.bind_external_texture(gpu, slot, img.view, pipelines.sampler)?;
        pages.push(img);
    }

    {
        let mut init_copies = Vec::with_capacity(STREAM_RESIDENT_TILES);
        for tile_idx in 0..STREAM_RESIDENT_TILES {
            let page_idx = tile_idx / tiles_per_page;
            let cell = tile_idx % tiles_per_page;
            init_copies.push(CopyItem {
                image: pages[page_idx].image,
                old_layout: pages[page_idx].layout,
                x: (cell % tiles_per_side) as i32 * TILE_DIM as i32,
                y: (cell / tiles_per_side) as i32 * TILE_DIM as i32,
                width: TILE_DIM,
                height: TILE_DIM,
            });
        }
        harness.wait_slot(gpu, 0)?;
        record_and_submit_copies(gpu, harness, 0, &init_copies)?;
        let _ = harness.wait_slot(gpu, 0)?;
        for p in &mut pages {
            p.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        }
    }

    let mut lru: VecDeque<usize> = (0..STREAM_RESIDENT_TILES).collect();
    let mut cpu_samples = Vec::with_capacity(STREAM_MEASURE_FRAMES);
    let mut wall_samples = Vec::with_capacity(STREAM_MEASURE_FRAMES);
    let mut gpu_samples = Vec::with_capacity(STREAM_MEASURE_FRAMES);
    let total_frames = STREAM_WARMUP_FRAMES + STREAM_MEASURE_FRAMES;

    for frame in 0..total_frames {
        let frame_slot = frame % FRAMES_IN_FLIGHT;
        let wall_t0 = Instant::now();
        if let Some(prev_gpu_ms) = harness.wait_slot(gpu, frame_slot)? {
            if frame >= STREAM_WARMUP_FRAMES + FRAMES_IN_FLIGHT {
                gpu_samples.push(prev_gpu_ms);
            }
        }

        let cpu_t0 = Instant::now();
        let mut copies = Vec::with_capacity(tiles_per_frame);
        for _ in 0..tiles_per_frame {
            let victim = lru.pop_front().unwrap();
            let page_idx = victim / tiles_per_page;
            let cell = victim % tiles_per_page;
            copies.push(CopyItem {
                image: pages[page_idx].image,
                old_layout: pages[page_idx].layout,
                x: (cell % tiles_per_side) as i32 * TILE_DIM as i32,
                y: (cell / tiles_per_side) as i32 * TILE_DIM as i32,
                width: TILE_DIM,
                height: TILE_DIM,
            });
            lru.push_back(victim);
        }
        record_and_submit_copies(gpu, harness, frame_slot, &copies)?;
        let cpu_ms = cpu_t0.elapsed().as_secs_f64() * 1000.0;
        let wall_ms = wall_t0.elapsed().as_secs_f64() * 1000.0;

        if frame >= STREAM_WARMUP_FRAMES {
            cpu_samples.push(cpu_ms);
            wall_samples.push(wall_ms);
        }
    }

    harness.drain_all(gpu, &mut gpu_samples, true)?;
    gpu_samples.truncate(STREAM_MEASURE_FRAMES);

    for p in pages {
        let s = p.bindless_slot;
        pipelines.unbind_external_texture(gpu, s)?;
        unsafe { p.destroy(gpu) };
        ext_slots.release(s);
    }

    Ok(StreamResult {
        label,
        tiles_per_frame,
        cpu_stats: compute_stats(&cpu_samples),
        wall_stats: compute_stats(&wall_samples),
        gpu_stats: compute_stats(&gpu_samples),
    })
}

fn run_stream_external_dynamic(
    gpu: &Gpu,
    pipelines: &Pipelines,
    harness: &mut BenchHarness,
    tiles_per_frame: usize,
    label: &'static str,
) -> Result<StreamResult, GpuError> {
    let mut ext_slots = ExternalTextureSlots::new();
    let mut resident: VecDeque<ManagedImage> = VecDeque::with_capacity(STREAM_RESIDENT_TILES);
    let mut deferred_destroy: [Vec<ManagedImage>; FRAMES_IN_FLIGHT] = [Vec::new(), Vec::new()];

    {
        let mut init_copies = Vec::with_capacity(STREAM_RESIDENT_TILES);
        for _ in 0..STREAM_RESIDENT_TILES {
            let slot = ext_slots.allocate().unwrap();
            let img = ManagedImage::create(gpu, TILE_DIM, TILE_DIM, slot)?;
            pipelines.bind_external_texture(gpu, slot, img.view, pipelines.sampler)?;
            init_copies.push(CopyItem {
                image: img.image,
                old_layout: img.layout,
                x: 0,
                y: 0,
                width: TILE_DIM,
                height: TILE_DIM,
            });
            resident.push_back(img);
        }
        harness.wait_slot(gpu, 0)?;
        record_and_submit_copies(gpu, harness, 0, &init_copies)?;
        let _ = harness.wait_slot(gpu, 0)?;
        for img in &mut resident {
            img.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        }
    }

    let mut cpu_samples = Vec::with_capacity(STREAM_MEASURE_FRAMES);
    let mut wall_samples = Vec::with_capacity(STREAM_MEASURE_FRAMES);
    let mut gpu_samples = Vec::with_capacity(STREAM_MEASURE_FRAMES);
    let total_frames = STREAM_WARMUP_FRAMES + STREAM_MEASURE_FRAMES;

    for frame in 0..total_frames {
        let frame_slot = frame % FRAMES_IN_FLIGHT;
        let wall_t0 = Instant::now();
        if let Some(prev_gpu_ms) = harness.wait_slot(gpu, frame_slot)? {
            if frame >= STREAM_WARMUP_FRAMES + FRAMES_IN_FLIGHT {
                gpu_samples.push(prev_gpu_ms);
            }
        }

        let cpu_t0 = Instant::now();
        for old in deferred_destroy[frame_slot].drain(..) {
            let s = old.bindless_slot;
            unsafe { old.destroy(gpu) };
            ext_slots.release(s);
        }

        let mut copies = Vec::with_capacity(tiles_per_frame);
        for _ in 0..tiles_per_frame {
            let victim = resident.pop_front().unwrap();
            pipelines.unbind_external_texture(gpu, victim.bindless_slot)?;
            deferred_destroy[frame_slot].push(victim);

            let new_slot = ext_slots.allocate().ok_or_else(|| {
                GpuError::InvalidArgument("external bindless slots exhausted".into())
            })?;
            let new_img = ManagedImage::create(gpu, TILE_DIM, TILE_DIM, new_slot)?;
            pipelines.bind_external_texture(gpu, new_slot, new_img.view, pipelines.sampler)?;
            copies.push(CopyItem {
                image: new_img.image,
                old_layout: new_img.layout,
                x: 0,
                y: 0,
                width: TILE_DIM,
                height: TILE_DIM,
            });
            resident.push_back(new_img);
        }

        record_and_submit_copies(gpu, harness, frame_slot, &copies)?;
        let len = resident.len();
        for img in resident.iter_mut().skip(len - tiles_per_frame) {
            img.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        }
        let cpu_ms = cpu_t0.elapsed().as_secs_f64() * 1000.0;
        let wall_ms = wall_t0.elapsed().as_secs_f64() * 1000.0;

        if frame >= STREAM_WARMUP_FRAMES {
            cpu_samples.push(cpu_ms);
            wall_samples.push(wall_ms);
        }
    }

    harness.drain_all(gpu, &mut gpu_samples, true)?;
    gpu_samples.truncate(STREAM_MEASURE_FRAMES);

    for queue in &mut deferred_destroy {
        for old in queue.drain(..) {
            let s = old.bindless_slot;
            unsafe { old.destroy(gpu) };
            ext_slots.release(s);
        }
    }
    for img in resident {
        let s = img.bindless_slot;
        pipelines.unbind_external_texture(gpu, s)?;
        unsafe { img.destroy(gpu) };
        ext_slots.release(s);
    }

    Ok(StreamResult {
        label,
        tiles_per_frame,
        cpu_stats: compute_stats(&cpu_samples),
        wall_stats: compute_stats(&wall_samples),
        gpu_stats: compute_stats(&gpu_samples),
    })
}

fn run_stream_external_pooled(
    gpu: &Gpu,
    pipelines: &Pipelines,
    harness: &mut BenchHarness,
    tiles_per_frame: usize,
    label: &'static str,
) -> Result<StreamResult, GpuError> {
    let mut ext_slots = ExternalTextureSlots::new();
    let mut pool: Vec<ManagedImage> = Vec::with_capacity(STREAM_RESIDENT_TILES);

    {
        let mut init_copies = Vec::with_capacity(STREAM_RESIDENT_TILES);
        for _ in 0..STREAM_RESIDENT_TILES {
            let slot = ext_slots.allocate().unwrap();
            let img = ManagedImage::create(gpu, TILE_DIM, TILE_DIM, slot)?;
            pipelines.bind_external_texture(gpu, slot, img.view, pipelines.sampler)?;
            init_copies.push(CopyItem {
                image: img.image,
                old_layout: img.layout,
                x: 0,
                y: 0,
                width: TILE_DIM,
                height: TILE_DIM,
            });
            pool.push(img);
        }
        harness.wait_slot(gpu, 0)?;
        record_and_submit_copies(gpu, harness, 0, &init_copies)?;
        let _ = harness.wait_slot(gpu, 0)?;
        for img in &mut pool {
            img.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        }
    }

    let mut lru: VecDeque<usize> = (0..STREAM_RESIDENT_TILES).collect();
    let mut cpu_samples = Vec::with_capacity(STREAM_MEASURE_FRAMES);
    let mut wall_samples = Vec::with_capacity(STREAM_MEASURE_FRAMES);
    let mut gpu_samples = Vec::with_capacity(STREAM_MEASURE_FRAMES);
    let total_frames = STREAM_WARMUP_FRAMES + STREAM_MEASURE_FRAMES;

    for frame in 0..total_frames {
        let frame_slot = frame % FRAMES_IN_FLIGHT;
        let wall_t0 = Instant::now();
        if let Some(prev_gpu_ms) = harness.wait_slot(gpu, frame_slot)? {
            if frame >= STREAM_WARMUP_FRAMES + FRAMES_IN_FLIGHT {
                gpu_samples.push(prev_gpu_ms);
            }
        }

        let cpu_t0 = Instant::now();
        let mut copies = Vec::with_capacity(tiles_per_frame);
        for _ in 0..tiles_per_frame {
            let victim = lru.pop_front().unwrap();
            copies.push(CopyItem {
                image: pool[victim].image,
                old_layout: pool[victim].layout,
                x: 0,
                y: 0,
                width: TILE_DIM,
                height: TILE_DIM,
            });
            lru.push_back(victim);
        }
        record_and_submit_copies(gpu, harness, frame_slot, &copies)?;
        let cpu_ms = cpu_t0.elapsed().as_secs_f64() * 1000.0;
        let wall_ms = wall_t0.elapsed().as_secs_f64() * 1000.0;

        if frame >= STREAM_WARMUP_FRAMES {
            cpu_samples.push(cpu_ms);
            wall_samples.push(wall_ms);
        }
    }

    harness.drain_all(gpu, &mut gpu_samples, true)?;
    gpu_samples.truncate(STREAM_MEASURE_FRAMES);

    for img in pool {
        let s = img.bindless_slot;
        pipelines.unbind_external_texture(gpu, s)?;
        unsafe { img.destroy(gpu) };
        ext_slots.release(s);
    }

    Ok(StreamResult {
        label,
        tiles_per_frame,
        cpu_stats: compute_stats(&cpu_samples),
        wall_stats: compute_stats(&wall_samples),
        gpu_stats: compute_stats(&gpu_samples),
    })
}

struct SteadyStateResult {
    label: &'static str,
    bindless_slots: usize,
    vk_alloc_count: usize,
    total_vram_mib: f64,
    create_256_ms: f64,
}

fn run_steady_state(
    gpu: &Gpu,
    pipelines: &Pipelines,
    page_dim: Option<u32>,
    label: &'static str,
) -> Result<SteadyStateResult, GpuError> {
    let mut ext_slots = ExternalTextureSlots::new();
    let (count, width, height) = match page_dim {
        Some(dim) => {
            let per_side = (dim / TILE_DIM) as usize;
            let per_page = per_side * per_side;
            (STEADY_RESIDENT_TILES.div_ceil(per_page), dim, dim)
        }
        None => (STEADY_RESIDENT_TILES, TILE_DIM, TILE_DIM),
    };

    gpu.wait_idle();
    let t0 = Instant::now();
    let mut images = Vec::with_capacity(count);
    let mut total_bytes: u64 = 0;
    for _ in 0..count {
        let slot = ext_slots.allocate().ok_or_else(|| {
            GpuError::InvalidArgument("external bindless slots exhausted in steady state".into())
        })?;
        let img = ManagedImage::create(gpu, width, height, slot)?;
        pipelines.bind_external_texture(gpu, slot, img.view, pipelines.sampler)?;
        total_bytes += img.allocation_size;
        images.push(img);
    }
    let create_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let used_slots = ext_slots.used() as usize;

    for img in images {
        let s = img.bindless_slot;
        pipelines.unbind_external_texture(gpu, s)?;
        unsafe { img.destroy(gpu) };
        ext_slots.release(s);
    }

    Ok(SteadyStateResult {
        label,
        bindless_slots: used_slots,
        vk_alloc_count: count,
        total_vram_mib: total_bytes as f64 / (1024.0 * 1024.0),
        create_256_ms: create_ms,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let gpu = Gpu::new(GpuConfig {
        app_name: "bench-bindless-tiles".into(),
        validation: false,
        prefer_discrete: true,
        frames_in_flight: FRAMES_IN_FLIGHT as u32,
        test_gpu_mode: TestGpuMode::Hardware,
        ..GpuConfig::default()
    })?;

    let (maj, min, pat) = gpu.api_version();
    println!("=== GPU Environment ===");
    println!("Device: {}", gpu.device_name());
    println!("Vulkan API: {maj}.{min}.{pat}");
    println!("Driver Version: 0x{:08X}", gpu.properties.driver_version);
    println!(
        "maxMemoryAllocationCount: {}",
        gpu.properties.limits.max_memory_allocation_count
    );
    println!(
        "optimalBufferCopyOffsetAlignment: {} B",
        gpu.properties.limits.optimal_buffer_copy_offset_alignment
    );
    println!(
        "timestampPeriod: {} ns",
        gpu.properties.limits.timestamp_period
    );
    println!(
        "EXTERNAL_TEXTURE_SLOTS: {} (frames_in_flight={})",
        EXTERNAL_TEXTURE_SLOTS, FRAMES_IN_FLIGHT
    );
    println!();

    let pipelines = Pipelines::new(&gpu)?;
    let staging_cap = (COLD_START_TILES as u64) * (TILE_BYTES as u64) + (4 << 20);
    let mut harness = BenchHarness::new(&gpu, staging_cap)?;

    println!("=== Scenario 1: Cold Start (64 x 512x512 RGBA8 = 64 MiB) ===");
    println!(
        "| Variant | Create+Bind (ms) | Upload CPU (ms) | GPU Time (ms) | Total (ms) | Effective Throughput (GB/s) | GPU Copy BW (GB/s) | vkAlloc | Slots |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|---:|---:|");
    let cold_results = [
        run_cold_start_atlas(&gpu, &pipelines, &mut harness, 2048, "A-2048 (16/page)")?,
        run_cold_start_atlas(&gpu, &pipelines, &mut harness, 4096, "A-4096 (64/page)")?,
        run_cold_start_external(
            &gpu,
            &pipelines,
            &mut harness,
            false,
            "B1 External (cold create)",
        )?,
        run_cold_start_external(
            &gpu,
            &pipelines,
            &mut harness,
            true,
            "B2 External (prewarmed)",
        )?,
    ];
    for r in &cold_results {
        println!(
            "| {} | {:.3} | {:.3} | {:.3} | {:.3} | {:.2} | {:.2} | {} | {} |",
            r.label,
            r.create_ms,
            r.upload_cpu_ms,
            r.gpu_ms,
            r.total_ms,
            r.throughput_gbps,
            r.gpu_bw_gbps,
            r.alloc_count,
            r.bindless_slots
        );
    }
    println!();

    println!(
        "=== Scenario 2: High-Freq Pan/Zoom LRU Streaming (200 frames, 64 resident tiles) ==="
    );
    println!(
        "| Batch | Variant | CPU Mean (ms) | CPU P95 (ms) | CPU P99 (ms) | CPU Max (ms) | GPU Mean (ms) | GPU P95 (ms) | GPU P99 (ms) | GPU Max (ms) | Wall Mean (ms) |"
    );
    println!("|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    for &k in &[8usize, 16, 32] {
        let rows = [
            run_stream_atlas(&gpu, &pipelines, &mut harness, 2048, k, "A-2048 (16/page)")?,
            run_stream_atlas(&gpu, &pipelines, &mut harness, 4096, k, "A-4096 (64/page)")?,
            run_stream_external_dynamic(
                &gpu,
                &pipelines,
                &mut harness,
                k,
                "B1 External (create/destroy)",
            )?,
            run_stream_external_pooled(
                &gpu,
                &pipelines,
                &mut harness,
                k,
                "B2 External (pooled overwrite)",
            )?,
        ];
        for r in &rows {
            println!(
                "| {} tiles ({} MiB) | {} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} |",
                r.tiles_per_frame,
                r.tiles_per_frame,
                r.label,
                r.cpu_stats.mean,
                r.cpu_stats.p95,
                r.cpu_stats.p99,
                r.cpu_stats.max,
                r.gpu_stats.mean,
                r.gpu_stats.p95,
                r.gpu_stats.p99,
                r.gpu_stats.max,
                r.wall_stats.mean
            );
        }
    }
    println!();

    println!(
        "=== Scenario 3: Multi-Tab / Canvas Steady State (256 resident tiles = 256 MiB logical) ==="
    );
    println!(
        "| Variant | Bindless Slots | Slot Utilization (/256) | vkAllocateMemory | Actual VRAM (MiB) | Overhead vs 256 MiB | Alloc+Bind 256 Tiles (ms) |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|");
    let steady_rows = [
        run_steady_state(&gpu, &pipelines, Some(2048), "A-2048 (16 pages)")?,
        run_steady_state(&gpu, &pipelines, Some(4096), "A-4096 (4 pages)")?,
        run_steady_state(&gpu, &pipelines, None, "B1/B2 External (256 images)")?,
    ];
    for r in &steady_rows {
        let util = (r.bindless_slots as f64 / EXTERNAL_TEXTURE_SLOTS as f64) * 100.0;
        let overhead = r.total_vram_mib - 256.0;
        println!(
            "| {} | {} | {:.1}% | {} | {:.2} | {:+.2} MiB | {:.3} |",
            r.label,
            r.bindless_slots,
            util,
            r.vk_alloc_count,
            r.total_vram_mib,
            overhead,
            r.create_256_ms
        );
    }

    unsafe {
        harness.destroy(&gpu);
        pipelines.destroy(&gpu);
    }
    gpu.destroy();
    Ok(())
}
