use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use unbound_gpu::{
    CustomViewportPass, GpuError, MemoryKind, ViewportDeviceContext, ViewportId, ViewportMsaa,
    ViewportPassContext, ViewportRenderPassDesc, vk,
};

pub const SHOWCASE_CUSTOM_VIEWPORT_ID: ViewportId = ViewportId::new(0x5348_4356);

pub const SHOWCASE_CUSTOM_VIEWPORT_BUFFER_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShowcaseViewportPalette {
    #[default]
    Aurora,
    Sunset,
    Emerald,
    Mono,
}

impl ShowcaseViewportPalette {
    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Sunset,
            2 => Self::Emerald,
            3 => Self::Mono,
            _ => Self::Aurora,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Aurora => "Aurora",
            Self::Sunset => "Sunset",
            Self::Emerald => "Emerald",
            Self::Mono => "Mono",
        }
    }

    #[must_use]
    pub const fn colors(self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        match self {
            Self::Aurora => ([0.06, 0.10, 0.24], [0.22, 0.56, 0.94], [0.96, 0.44, 0.64]),
            Self::Sunset => ([0.26, 0.08, 0.14], [0.92, 0.44, 0.16], [0.99, 0.88, 0.34]),
            Self::Emerald => ([0.04, 0.18, 0.15], [0.16, 0.76, 0.56], [0.80, 0.96, 0.40]),
            Self::Mono => ([0.10, 0.11, 0.13], [0.76, 0.78, 0.82], [0.98, 0.98, 0.98]),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShowcaseViewportPassState {
    pub palette: ShowcaseViewportPalette,
    pub phase: f32,
    pub msaa: ViewportMsaa,
    pub transparent_bg: bool,
    pub is_dark: bool,
}

impl Default for ShowcaseViewportPassState {
    fn default() -> Self {
        Self {
            palette: ShowcaseViewportPalette::Aurora,
            phase: 0.35,
            msaa: ViewportMsaa::X4,
            transparent_bg: false,
            is_dark: true,
        }
    }
}

#[derive(Debug)]
pub struct ShowcaseCustomViewportPass {
    viewport_id: ViewportId,
    shared: Arc<Mutex<ShowcaseViewportPassState>>,
    reported_vram_bytes: Arc<AtomicU64>,
    attach_count: Arc<AtomicU64>,
    buffer: Option<vk::Buffer>,
    memory: Option<vk::DeviceMemory>,
    allocated_bytes: u64,
}

impl ShowcaseCustomViewportPass {
    #[must_use]
    pub fn new(
        viewport_id: ViewportId,
        shared: Arc<Mutex<ShowcaseViewportPassState>>,
        reported_vram_bytes: Arc<AtomicU64>,
        attach_count: Arc<AtomicU64>,
    ) -> Self {
        Self {
            viewport_id,
            shared,
            reported_vram_bytes,
            attach_count,
            buffer: None,
            memory: None,
            allocated_bytes: 0,
        }
    }
}

impl CustomViewportPass for ShowcaseCustomViewportPass {
    fn viewport_id(&self) -> ViewportId {
        self.viewport_id
    }

    fn debug_label(&self) -> Option<&str> {
        Some("showcase.custom_viewport.gradient_pass")
    }

    fn render_pass_desc(&self) -> ViewportRenderPassDesc {
        let state = self.shared.lock().map(|s| *s).unwrap_or_default();
        let mut desc = ViewportRenderPassDesc::new(self.viewport_id);
        desc.sample_count = state.msaa;
        desc.clear_color = if state.transparent_bg {
            [0.0, 0.0, 0.0, 0.0]
        } else if state.is_dark {
            [0.08, 0.10, 0.15, 1.0]
        } else {
            [0.91, 0.93, 0.96, 1.0]
        };
        desc
    }

    fn on_attach(&mut self, dev: &ViewportDeviceContext<'_>) -> Result<(), GpuError> {
        // SAFETY: 通过受控设备上下文分配设备本地演示缓冲区并以加锁一次性命令填充。
        unsafe {
            let buffer = dev
                .device
                .create_buffer(
                    &vk::BufferCreateInfo::default()
                        .size(SHOWCASE_CUSTOM_VIEWPORT_BUFFER_BYTES)
                        .usage(vk::BufferUsageFlags::TRANSFER_DST)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE),
                    None,
                )
                .map_err(GpuError::from)?;
            let req = dev.device.get_buffer_memory_requirements(buffer);
            let Some(type_index) =
                dev.memory_type_index_for_bits(req.memory_type_bits, MemoryKind::DeviceLocal)
            else {
                dev.device.destroy_buffer(buffer, None);
                return Err(GpuError::Allocation(
                    "no device-local memory for showcase custom viewport pass".into(),
                ));
            };
            let memory = dev
                .device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(type_index),
                    None,
                )
                .map_err(GpuError::from)?;
            dev.device
                .bind_buffer_memory(buffer, memory, 0)
                .map_err(GpuError::from)?;
            dev.with_single_time_cmd(|device, cmd| {
                device.cmd_fill_buffer(
                    cmd,
                    buffer,
                    0,
                    SHOWCASE_CUSTOM_VIEWPORT_BUFFER_BYTES,
                    0x5348_4356,
                );
                Ok(())
            })?;
            self.buffer = Some(buffer);
            self.memory = Some(memory);
            self.allocated_bytes = req.size;
        }
        self.reported_vram_bytes
            .store(self.allocated_bytes, Ordering::Relaxed);
        self.attach_count.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn on_detach(&mut self, dev: &ViewportDeviceContext<'_>) {
        // SAFETY: 宿主在 `on_detach` 前已完成设备空闲或围栏同步。
        unsafe {
            if let Some(buffer) = self.buffer.take() {
                dev.device.destroy_buffer(buffer, None);
            }
            if let Some(memory) = self.memory.take() {
                dev.device.free_memory(memory, None);
            }
        }
        self.allocated_bytes = 0;
        self.reported_vram_bytes.store(0, Ordering::Relaxed);
    }

    fn vram_bytes(&self) -> u64 {
        self.allocated_bytes
    }

    fn record_pass(&mut self, ctx: &ViewportPassContext<'_>) {
        let (w, h) = ctx.extent;
        if w == 0 || h == 0 {
            return;
        }
        let state = self.shared.lock().map(|s| *s).unwrap_or_default();
        let (top, bottom, accent) = state.palette.colors();

        if !state.transparent_bg {
            let bands = 24u32;
            for i in 0..bands {
                let y0 = (h * i) / bands;
                let y1 = (h * (i + 1)) / bands;
                let bh = y1.saturating_sub(y0);
                if bh == 0 {
                    continue;
                }
                let t = i as f32 / (bands - 1) as f32;
                let color = [
                    top[0] + (bottom[0] - top[0]) * t,
                    top[1] + (bottom[1] - top[1]) * t,
                    top[2] + (bottom[2] - top[2]) * t,
                    1.0,
                ];
                let att = vk::ClearAttachment {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    color_attachment: 0,
                    clear_value: vk::ClearValue {
                        color: vk::ClearColorValue { float32: color },
                    },
                };
                let rect = vk::ClearRect {
                    rect: vk::Rect2D {
                        offset: vk::Offset2D { x: 0, y: y0 as i32 },
                        extent: vk::Extent2D {
                            width: w,
                            height: bh,
                        },
                    },
                    base_array_layer: 0,
                    layer_count: 1,
                };
                // SAFETY: 命令缓冲区处于宿主开启的 Dynamic Rendering Pass 内且矩形严格在附件范围内。
                unsafe {
                    ctx.device.cmd_clear_attachments(ctx.cmd, &[att], &[rect]);
                }
            }
        }

        let slices = 18u32;
        let cx = w as f32 * 0.5;
        let cy = h as f32 * 0.5;
        let radius_x = (w as f32 * 0.28).max(24.0);
        let radius_y = (h as f32 * 0.30).max(24.0);
        let wobble = state.phase.sin() * (w as f32 * 0.08);
        let tilt = state.phase.cos() * 0.25;

        for s in 0..slices {
            let frac = (s as f32 + 0.5) / slices as f32;
            let tri_width = (1.0 - frac) * radius_x * 1.85;
            let bar_w = (tri_width.round() as u32).clamp(4, w);
            let bar_h = ((radius_y * 2.0) / slices as f32).ceil().max(2.0) as u32;
            let y_f = (cy - radius_y) + frac * (radius_y * 2.0);
            let x_f = cx + wobble + (frac - 0.5) * radius_x * tilt - (bar_w as f32 * 0.5);
            let x0 = (x_f.round() as i32).clamp(0, w.saturating_sub(bar_w) as i32);
            let y0 = (y_f.round() as i32).clamp(0, h.saturating_sub(bar_h) as i32);

            let mix = (0.25 + 0.75 * frac).clamp(0.0, 1.0);
            let color = [
                accent[0] * mix + bottom[0] * (1.0 - mix),
                accent[1] * mix + bottom[1] * (1.0 - mix),
                accent[2] * mix + bottom[2] * (1.0 - mix),
                1.0,
            ];
            let att = vk::ClearAttachment {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                color_attachment: 0,
                clear_value: vk::ClearValue {
                    color: vk::ClearColorValue { float32: color },
                },
            };
            let rect = vk::ClearRect {
                rect: vk::Rect2D {
                    offset: vk::Offset2D { x: x0, y: y0 },
                    extent: vk::Extent2D {
                        width: bar_w,
                        height: bar_h.min(h.saturating_sub(y0 as u32)),
                    },
                },
                base_array_layer: 0,
                layer_count: 1,
            };
            if rect.rect.extent.width == 0 || rect.rect.extent.height == 0 {
                continue;
            }
            // SAFETY: 坐标与尺寸均已钳制至当前离屏附件像素范围。
            unsafe {
                ctx.device.cmd_clear_attachments(ctx.cmd, &[att], &[rect]);
            }
        }
    }
}
