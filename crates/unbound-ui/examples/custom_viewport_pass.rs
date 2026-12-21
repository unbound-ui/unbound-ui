//! 最小外部自定义 Vulkan 视口 Pass 接入示例（`CustomViewportPass` v2）。
//!
//! 演示第三方渲染引擎或自定义 GPU 管线通过 4 步标准流程接入 `unbound-ui`：
//! 1. 实现 [`CustomViewportPass`]（`on_attach` / `on_detach` / `vram_bytes` / `record_pass`）；
//! 2. 在 [`UnboundApp::register_viewport_pass_factory`] 注册 Pass 工厂（自动支持 `DeviceLost` 重建恢复）；
//! 3. 在 [`UnboundApp::draw`] 通过 [`UiCanvas::custom_viewport`] 声明视口布局与合成参数；
//! 4. 通过 `Arc<Mutex<...>>` 共享状态响应交互并调用 `ctx.invalidate()` 按需重绘（静止态严格保持 0-FPS 休眠）。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use unbound_gpu::{GpuError, MemoryKind, vk};
use unbound_ui::desktop::ViewportPassRegistrar;
use unbound_ui::gpu::{
    CustomViewportPass, ViewportDeviceContext, ViewportPassContext, ViewportRenderPassDesc,
};
use unbound_ui::prelude::*;
use unbound_ui::widgets::CustomViewportDesc;
use unbound_ui::{app::ViewportId, gpu::ViewportMsaa};

/// 示例自定义视口的稳定标识。
const DEMO_VIEWPORT_ID: ViewportId = ViewportId::new(0x4558_0001);

/// 演示用设备本地缓冲区大小（64 KiB，用于在 DevTools 显存盘点中上报真实显存占用）。
const DEMO_BUFFER_BYTES: u64 = 64 * 1024;

/// 交互控制按钮布局常量。
const BTN_PALETTE: Rect = Rect::new(24.0, 56.0, 152.0, 32.0);
const BTN_STEP: Rect = Rect::new(188.0, 56.0, 144.0, 32.0);
const BTN_THEME: Rect = Rect::new(344.0, 56.0, 132.0, 32.0);

/// 跨 UI 线程与 GPU 渲染线程共享的轻量状态（`DeviceLost` 后新 Pass 实例自动复用同一份状态）。
#[derive(Debug, Default)]
struct SharedPassState {
    palette_index: usize,
    step_count: u32,
}

/// 第 1 步：实现领域无关的 [`CustomViewportPass`] v2。
#[derive(Debug)]
struct GradientBarsPass {
    shared: Arc<Mutex<SharedPassState>>,
    attach_count: Arc<AtomicU64>,
    buffer: Option<vk::Buffer>,
    memory: Option<vk::DeviceMemory>,
    allocated_bytes: u64,
}

impl GradientBarsPass {
    fn new(shared: Arc<Mutex<SharedPassState>>, attach_count: Arc<AtomicU64>) -> Self {
        Self {
            shared,
            attach_count,
            buffer: None,
            memory: None,
            allocated_bytes: 0,
        }
    }
}

impl CustomViewportPass for GradientBarsPass {
    fn viewport_id(&self) -> ViewportId {
        DEMO_VIEWPORT_ID
    }

    fn debug_label(&self) -> Option<&str> {
        Some("example.custom_viewport.gradient_bars")
    }

    fn render_pass_desc(&self) -> ViewportRenderPassDesc {
        let mut desc = ViewportRenderPassDesc::new(DEMO_VIEWPORT_ID);
        desc.sample_count = ViewportMsaa::X4;
        desc.clear_color = [0.06, 0.08, 0.13, 1.0];
        desc
    }

    fn on_attach(&mut self, dev: &ViewportDeviceContext<'_>) -> Result<(), GpuError> {
        // SAFETY: 借助受控设备上下文分配设备本地演示缓冲区并通过加锁一次性命令初始化。
        unsafe {
            let buffer = dev
                .device
                .create_buffer(
                    &vk::BufferCreateInfo::default()
                        .size(DEMO_BUFFER_BYTES)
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
                    "no device-local memory for example pass".into(),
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
                device.cmd_fill_buffer(cmd, buffer, 0, DEMO_BUFFER_BYTES, 0x0044_AAFF);
                Ok(())
            })?;
            self.buffer = Some(buffer);
            self.memory = Some(memory);
            self.allocated_bytes = req.size;
        }
        self.attach_count.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn on_detach(&mut self, dev: &ViewportDeviceContext<'_>) {
        // SAFETY: 宿主保证在 `on_detach` 前已完成设备空闲或围栏同步。
        unsafe {
            if let Some(buffer) = self.buffer.take() {
                dev.device.destroy_buffer(buffer, None);
            }
            if let Some(memory) = self.memory.take() {
                dev.device.free_memory(memory, None);
            }
        }
        self.allocated_bytes = 0;
    }

    fn vram_bytes(&self) -> u64 {
        self.allocated_bytes
    }

    fn record_pass(&mut self, ctx: &ViewportPassContext<'_>) {
        let (w, h) = ctx.extent;
        if w == 0 || h == 0 {
            return;
        }
        let (palette_idx, step) = self
            .shared
            .lock()
            .map(|s| (s.palette_index, s.step_count))
            .unwrap_or((0, 0));

        let (start, end, accent) = match palette_idx % 3 {
            1 => ([0.24, 0.08, 0.14], [0.88, 0.42, 0.16], [0.98, 0.86, 0.34]),
            2 => ([0.05, 0.18, 0.15], [0.16, 0.72, 0.56], [0.76, 0.96, 0.42]),
            _ => ([0.06, 0.10, 0.24], [0.22, 0.54, 0.92], [0.96, 0.46, 0.62]),
        };

        // 在宿主托管的 Dynamic Rendering Pass 内用 `cmd_clear_attachments` 绘制渐变条带与步进高亮块。
        let bands = 12u32;
        for i in 0..bands {
            let y0 = (h * i) / bands;
            let y1 = (h * (i + 1)) / bands;
            let bh = y1.saturating_sub(y0);
            if bh == 0 {
                continue;
            }
            let t = i as f32 / (bands - 1) as f32;
            let color = [
                start[0] + (end[0] - start[0]) * t,
                start[1] + (end[1] - start[1]) * t,
                start[2] + (end[2] - start[2]) * t,
                1.0,
            ];
            let attachment = vk::ClearAttachment {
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
            // SAFETY: 当前命令缓冲区处于宿主开启的 `HostManaged` Dynamic Rendering Pass 内且坐标在附件范围内。
            unsafe {
                ctx.device
                    .cmd_clear_attachments(ctx.cmd, &[attachment], &[rect]);
            }
        }

        // 绘制随 `step` 步进移动的居中几何块，直观验证按需重绘与 0-FPS 休眠契约。
        let angle = step as f32 * 0.45;
        let box_w = (w / 6).max(24).min(w);
        let box_h = (h / 5).max(24).min(h);
        let cx = ((w as f32 * 0.5) + angle.cos() * (w as f32 * 0.25)) as i32 - (box_w as i32 / 2);
        let cy = ((h as f32 * 0.5) + angle.sin() * (h as f32 * 0.22)) as i32 - (box_h as i32 / 2);
        let x0 = cx.clamp(0, w.saturating_sub(box_w) as i32);
        let y0 = cy.clamp(0, h.saturating_sub(box_h) as i32);
        let accent_att = vk::ClearAttachment {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            color_attachment: 0,
            clear_value: vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: [accent[0], accent[1], accent[2], 1.0],
                },
            },
        };
        let accent_rect = vk::ClearRect {
            rect: vk::Rect2D {
                offset: vk::Offset2D { x: x0, y: y0 },
                extent: vk::Extent2D {
                    width: box_w,
                    height: box_h,
                },
            },
            base_array_layer: 0,
            layer_count: 1,
        };
        // SAFETY: `accent_rect` 已钳制在当前离屏附件像素边界内。
        unsafe {
            ctx.device
                .cmd_clear_attachments(ctx.cmd, &[accent_att], &[accent_rect]);
        }
    }
}

struct CustomViewportDemoApp {
    shared: Arc<Mutex<SharedPassState>>,
    attach_count: Arc<AtomicU64>,
}

impl UnboundApp for CustomViewportDemoApp {
    fn title(&self) -> &str {
        "Custom Viewport Pass Example"
    }

    fn subtitle(&self) -> &str {
        "CustomViewportPass v2 + 0-FPS Idle"
    }

    // 第 2 步：注册 Pass 工厂；宿主初始化及 `DeviceLost` 重建时自动调用并复用共享状态。
    fn register_viewport_pass_factory(&mut self, registrar: &mut ViewportPassRegistrar) {
        let shared = Arc::clone(&self.shared);
        let attach_count = Arc::clone(&self.attach_count);
        registrar.register(move || {
            Box::new(GradientBarsPass::new(
                Arc::clone(&shared),
                Arc::clone(&attach_count),
            ))
        });
    }

    // 第 3 步：在 `draw` 中通过 `UiCanvas::custom_viewport` 挂载视口（严禁在绘制期自增动画状态）。
    fn draw(&mut self, ctx: &AppContext, canvas: &mut UiCanvas<'_>) {
        let content = ctx.content_rect();
        if !ctx.is_backdrop_active() {
            canvas.rect(content, 0.0, Token::SURFACE);
        }

        let (palette_idx, step_count) = self
            .shared
            .lock()
            .map(|s| (s.palette_index, s.step_count))
            .unwrap_or((0, 0));
        let palette_name = match palette_idx % 3 {
            1 => "Sunset",
            2 => "Emerald",
            _ => "Aurora",
        };
        let attaches = self.attach_count.load(Ordering::Relaxed);

        canvas.text(
            Vec2::new(24.0, content.origin.y + 18.0),
            &format!(
                "Palette: {palette_name} | Step: {step_count} | Attaches: {attaches} | Idle 0-FPS"
            ),
            15.0,
            Token::TEXT_PRIMARY,
        );

        let palette_btn = Rect::new(
            BTN_PALETTE.origin.x,
            content.origin.y + BTN_PALETTE.origin.y,
            BTN_PALETTE.size.x,
            BTN_PALETTE.size.y,
        );
        let step_btn = Rect::new(
            BTN_STEP.origin.x,
            content.origin.y + BTN_STEP.origin.y,
            BTN_STEP.size.x,
            BTN_STEP.size.y,
        );
        let theme_btn = Rect::new(
            BTN_THEME.origin.x,
            content.origin.y + BTN_THEME.origin.y,
            BTN_THEME.size.x,
            BTN_THEME.size.y,
        );

        for (rect, label) in [
            (palette_btn, "Cycle Palette"),
            (step_btn, "Step Pattern"),
            (theme_btn, "Toggle Theme"),
        ] {
            canvas.outlined(rect, 6.0, Token::SURFACE_RAISED, Token::OUTLINE, 1.0);
            canvas.text(
                Vec2::new(rect.origin.x + 12.0, rect.origin.y + 8.0),
                label,
                13.0,
                Token::TEXT_PRIMARY,
            );
        }

        let vp_top = content.origin.y + 104.0;
        let vp_rect = Rect::new(
            24.0,
            vp_top,
            (content.size.x - 48.0).max(160.0),
            (content.max().y - vp_top - 24.0).max(160.0),
        );
        let vp_desc = CustomViewportDesc::new(DEMO_VIEWPORT_ID)
            .with_size(vp_rect.size)
            .with_radius([10.0; 4])
            .with_border(1.0, Token::OUTLINE)
            .with_alt("Custom Vulkan Viewport");
        canvas.custom_viewport(vp_rect, &vp_desc);
    }

    // 第 4 步：响应交互更新共享状态并调用 `ctx.invalidate()` 触发按需单帧重绘。
    fn on_click(&mut self, ctx: &mut AppContext, x: f32, y: f32) {
        let local_y = y - ctx.content_rect().origin.y;
        let hit = |r: Rect| {
            x >= r.origin.x
                && x <= r.origin.x + r.size.x
                && local_y >= r.origin.y
                && local_y <= r.origin.y + r.size.y
        };
        if hit(BTN_PALETTE) {
            if let Ok(mut s) = self.shared.lock() {
                s.palette_index = (s.palette_index + 1) % 3;
            }
            ctx.invalidate();
        } else if hit(BTN_STEP) {
            if let Ok(mut s) = self.shared.lock() {
                s.step_count = s.step_count.wrapping_add(1);
            }
            ctx.invalidate();
        } else if hit(BTN_THEME) {
            ctx.toggle_theme();
        }
    }
}

fn main() {
    let config = AppConfig {
        title: String::from("Custom Viewport Pass Example"),
        ..AppConfig::default()
    };
    let app = CustomViewportDemoApp {
        shared: Arc::new(Mutex::new(SharedPassState::default())),
        attach_count: Arc::new(AtomicU64::new(0)),
    };
    if let Err(err) = run_app(config, app) {
        eprintln!("error: {err}");
    }
}
