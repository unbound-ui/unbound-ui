//! 理论极限空壳探针（ADR-0092）：最小化原生窗口 / 无头离屏 Vulkan 设备初始化与首帧清屏呈现基准。
//!
//! 用途：
//! * 在云端热机与真机上测算目标硬件/驱动的「OS 进程创建 + Vulkan 设备/交换链 + 首帧清屏 Present」
//!   物理理论下限，为框架及自举展台的启动追速提供客观标尺；
//! * Windows 桌面环境下默认创建极简原生 Win32 窗口（零框架/事件循环样板）并通过 `Swapchain`
//!   完成首帧清屏呈现；
//! * Linux 或显式传入 `--headless` 时自动走无头离屏 Vulkan 图像清屏并等待围栏完成，兼容无头软光栅环境；
//! * 结束时向 stdout 输出与 `StartupTrace` 对齐的单行 JSON 里程碑。

#![deny(unsafe_op_in_unsafe_fn)]

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use ash::vk;
use unbound_gpu::{Gpu, GpuConfig, GpuError, MemoryKind, TestGpuMode};

#[cfg(windows)]
use unbound_gpu::{PresentConfig, Surface, Swapchain};

/// 命令行运行配置。
#[derive(Clone, Copy, Debug)]
struct ProbeArgs {
    headless: bool,
    software: bool,
    width: u32,
    height: u32,
}

impl Default for ProbeArgs {
    fn default() -> Self {
        Self {
            headless: !cfg!(windows),
            software: false,
            width: 1280,
            height: 720,
        }
    }
}

/// 解析空壳探针命令行参数。
fn parse_args() -> ProbeArgs {
    let mut cfg = ProbeArgs::default();
    let mut iter = std::env::args().skip(1);
    while let Some(arg) = iter.next() {
        if arg == "--headless" {
            cfg.headless = true;
        } else if arg == "--windowed" {
            cfg.headless = false;
        } else if arg == "--software" {
            cfg.software = true;
        } else if arg == "--width" {
            if let Some(v) = iter.next().and_then(|s| s.parse::<u32>().ok()) {
                cfg.width = v.max(1);
            }
        } else if let Some(v) = arg
            .strip_prefix("--width=")
            .and_then(|s| s.parse::<u32>().ok())
        {
            cfg.width = v.max(1);
        } else if arg == "--height" {
            if let Some(v) = iter.next().and_then(|s| s.parse::<u32>().ok()) {
                cfg.height = v.max(1);
            }
        } else if let Some(v) = arg
            .strip_prefix("--height=")
            .and_then(|s| s.parse::<u32>().ok())
        {
            cfg.height = v.max(1);
        }
    }
    cfg
}

/// 将时长换算为保留三位小数的毫秒值。
#[inline]
fn to_ms(d: Duration) -> f64 {
    let raw = d.as_secs_f64() * 1_000.0;
    (raw * 1_000.0).round() / 1_000.0
}

/// 进程启动锚定计时器（t=0 为操作系统进程真实创建时间）。
struct ProbeClock {
    base_offset: Duration,
    anchor: Instant,
    last_ms: f64,
}

impl ProbeClock {
    fn new() -> Self {
        Self {
            base_offset: query_process_start_offset().unwrap_or(Duration::ZERO),
            anchor: Instant::now(),
            last_ms: 0.0,
        }
    }

    fn now_ms(&mut self) -> f64 {
        let total = self.base_offset.saturating_add(self.anchor.elapsed());
        let ms = to_ms(total).max(self.last_ms);
        self.last_ms = ms;
        ms
    }
}

/// 查询操作系统进程创建时间至今的偏移量。
fn query_process_start_offset() -> Option<Duration> {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Clone, Copy, Default)]
        struct FileTime {
            low_date_time: u32,
            high_date_time: u32,
        }

        impl FileTime {
            const fn as_u64(self) -> u64 {
                ((self.high_date_time as u64) << 32) | (self.low_date_time as u64)
            }
        }

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> isize;
            fn GetProcessTimes(
                process: isize,
                creation_time: *mut FileTime,
                exit_time: *mut FileTime,
                kernel_time: *mut FileTime,
                user_time: *mut FileTime,
            ) -> i32;
            fn GetSystemTimeAsFileTime(system_time_as_file_time: *mut FileTime);
        }

        let mut creation = FileTime::default();
        let mut exit = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        let mut now = FileTime::default();
        // SAFETY: 栈上 `FileTime` 对齐且可写，伪句柄始终有效。
        let ok = unsafe {
            let handle = GetCurrentProcess();
            let res = GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user);
            if res != 0 {
                GetSystemTimeAsFileTime(&mut now);
            }
            res != 0
        };
        if !ok {
            return None;
        }
        let delta_100ns = now.as_u64().saturating_sub(creation.as_u64());
        let secs = delta_100ns / 10_000_000;
        let rem_100ns = (delta_100ns % 10_000_000) as u32;
        Some(Duration::new(secs, rem_100ns * 100))
    }
    #[cfg(target_os = "linux")]
    {
        const SC_CLK_TCK: i32 = 2;
        unsafe extern "C" {
            fn sysconf(name: i32) -> isize;
        }
        let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
        let uptime = std::fs::read_to_string("/proc/uptime").ok()?;
        let rparen = stat.rfind(')')?;
        let starttime_ticks = stat
            .get(rparen + 1..)?
            .split_whitespace()
            .nth(19)?
            .parse::<u64>()
            .ok()?;
        let uptime_secs = uptime.split_whitespace().next()?.parse::<f64>().ok()?;
        // SAFETY: `sysconf(_SC_CLK_TCK)` 为只读 POSIX 系统常量查询。
        let raw_tck = unsafe { sysconf(SC_CLK_TCK) };
        let clk_tck = u64::try_from(raw_tck)
            .ok()
            .filter(|&v| v > 0)
            .unwrap_or(100);
        let elapsed_secs = (uptime_secs - (starttime_ticks as f64) / (clk_tck as f64)).max(0.0);
        if elapsed_secs.is_finite() {
            Some(Duration::from_secs_f64(elapsed_secs))
        } else {
            None
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

/// 将 JSON 字符串值中的特殊字符进行最小安全转义。
fn escape_json_str(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

/// 提取 Vulkan 物理设备可读名称。
fn gpu_device_name(gpu: &Gpu) -> String {
    let raw = &gpu.properties.device_name;
    let len = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let bytes: Vec<u8> = raw[..len].iter().map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// 探针输出汇总结构。
struct ProbeOutcome {
    mode: &'static str,
    device_name: String,
    main_entry_ms: f64,
    window_created_ms: f64,
    gpu_ready_ms: f64,
    text_ready_ms: f64,
    first_frame_cpu_ms: f64,
    first_present_ms: f64,
    interactive_ready_ms: f64,
}

impl ProbeOutcome {
    fn to_json_line(&self) -> String {
        let mut line = String::with_capacity(256);
        let _ = write!(
            line,
            "{{\"probe\":\"startup_floor_probe\",\"mode\":\"{}\",\"device_name\":\"{}\",\
             \"main_entry_ms\":{:.3},\"window_created_ms\":{:.3},\"gpu_ready_ms\":{:.3},\
             \"text_ready_ms\":{:.3},\"first_frame_cpu_ms\":{:.3},\"first_present_ms\":{:.3},\
             \"interactive_ready_ms\":{:.3},\"pipeline_cache_hit\":false}}",
            self.mode,
            escape_json_str(&self.device_name),
            self.main_entry_ms,
            self.window_created_ms,
            self.gpu_ready_ms,
            self.text_ready_ms,
            self.first_frame_cpu_ms,
            self.first_present_ms,
            self.interactive_ready_ms,
        );
        line
    }
}

/// 无头离屏清屏路径：创建 Vulkan 设备与离屏图像，执行单次清屏提交并等待围栏完成。
fn run_headless_probe(
    args: ProbeArgs,
    clock: &mut ProbeClock,
    main_entry_ms: f64,
) -> Result<ProbeOutcome, GpuError> {
    let window_created_ms = main_entry_ms;
    let gpu = Gpu::new(GpuConfig {
        app_name: "startup_floor_probe".into(),
        validation: false,
        pool_capacity: 1 << 20,
        ring_capacity: 1 << 20,
        test_gpu_mode: if args.software {
            TestGpuMode::Cpu
        } else {
            TestGpuMode::Auto
        },
        ..GpuConfig::default()
    })?;
    let gpu_ready_ms = clock.now_ms();
    let text_ready_ms = gpu_ready_ms;
    let device_name = gpu_device_name(&gpu);

    let result = (|| -> Result<(f64, f64), GpuError> {
        let device = &gpu.device;
        // SAFETY: 设备句柄有效，按 Vulkan 规范创建离屏图像与同步原语。
        let image = unsafe {
            device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(vk::Format::R8G8B8A8_UNORM)
                        .extent(vk::Extent3D {
                            width: args.width,
                            height: args.height,
                            depth: 1,
                        })
                        .mip_levels(1)
                        .array_layers(1)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(
                            vk::ImageUsageFlags::TRANSFER_DST
                                | vk::ImageUsageFlags::COLOR_ATTACHMENT,
                        )
                        .initial_layout(vk::ImageLayout::UNDEFINED),
                    None,
                )
                .map_err(GpuError::from)?
        };

        let req = unsafe { device.get_image_memory_requirements(image) };
        let Some(mem_type) =
            gpu.memory_type_index_for_bits(req.memory_type_bits, MemoryKind::DeviceLocal)
        else {
            unsafe { device.destroy_image(image, None) };
            return Err(GpuError::Allocation(
                "no DeviceLocal memory type for probe image".into(),
            ));
        };

        let memory = unsafe {
            device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(mem_type),
                    None,
                )
                .map_err(GpuError::from)?
        };
        if let Err(err) = unsafe { device.bind_image_memory(image, memory, 0) } {
            unsafe {
                device.destroy_image(image, None);
                device.free_memory(memory, None);
            }
            return Err(GpuError::from(err));
        }

        let cmd_pool = unsafe {
            device
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(gpu.families.graphics)
                        .flags(vk::CommandPoolCreateFlags::TRANSIENT),
                    None,
                )
                .map_err(GpuError::from)?
        };
        let cmd = unsafe {
            device
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(cmd_pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(1),
                )
                .map_err(GpuError::from)?[0]
        };
        let fence = unsafe {
            device
                .create_fence(&vk::FenceCreateInfo::default(), None)
                .map_err(GpuError::from)?
        };

        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);

        let to_transfer = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
            .dst_stage_mask(vk::PipelineStageFlags2::CLEAR)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .image(image)
            .subresource_range(range);

        let to_general = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::BOTTOM_OF_PIPE)
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::GENERAL)
            .image(image)
            .subresource_range(range);

        let clear = vk::ClearColorValue {
            float32: [0.09, 0.11, 0.14, 1.0],
        };

        // SAFETY: 命令缓冲处于录制态，所有引用的图像与屏障均在本函数栈帧内保持有效。
        unsafe {
            device
                .begin_command_buffer(
                    cmd,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
                .map_err(GpuError::from)?;
            device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&[to_transfer]),
            );
            device.cmd_clear_color_image(
                cmd,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &clear,
                &[range],
            );
            device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&[to_general]),
            );
            device.end_command_buffer(cmd).map_err(GpuError::from)?;
        }

        let first_frame_cpu_ms = clock.now_ms();

        let submit_info = [vk::SubmitInfo::default().command_buffers(std::slice::from_ref(&cmd))];
        // SAFETY: 命令缓冲已完成录制，围栏由本函数持有并在销毁前等待完成。
        unsafe {
            device
                .queue_submit(gpu.graphics_queue, &submit_info, fence)
                .map_err(GpuError::from)?;
            device
                .wait_for_fences(&[fence], true, u64::MAX)
                .map_err(GpuError::from)?;
        }

        let first_present_ms = clock.now_ms();

        // SAFETY: 围栏已触发，所有 GPU 资源均已空闲可安全销毁。
        unsafe {
            device.destroy_fence(fence, None);
            device.destroy_command_pool(cmd_pool, None);
            device.destroy_image(image, None);
            device.free_memory(memory, None);
        }

        Ok((first_frame_cpu_ms, first_present_ms))
    })();

    gpu.destroy();

    let (first_frame_cpu_ms, first_present_ms) = result?;
    let interactive_ready_ms = clock.now_ms();
    Ok(ProbeOutcome {
        mode: "headless",
        device_name,
        main_entry_ms,
        window_created_ms,
        gpu_ready_ms,
        text_ready_ms,
        first_frame_cpu_ms,
        first_present_ms,
        interactive_ready_ms,
    })
}

/// Windows 最小原生窗口 + Vulkan 交换链清屏呈现路径。
#[cfg(windows)]
fn run_win32_windowed_probe(
    args: ProbeArgs,
    clock: &mut ProbeClock,
    main_entry_ms: f64,
) -> Result<ProbeOutcome, GpuError> {
    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(isize, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: isize,
        h_icon: isize,
        h_cursor: isize,
        hbr_background: isize,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: isize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(module_name: *const u16) -> isize;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn RegisterClassExW(wnd_class: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: isize,
            menu: isize,
            instance: isize,
            param: *mut core::ffi::c_void,
        ) -> isize;
        fn ShowWindow(hwnd: isize, cmd_show: i32) -> i32;
        fn DestroyWindow(hwnd: isize) -> i32;
    }

    const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
    const CW_USEDEFAULT: i32 = -2_147_483_648;
    const SW_SHOWNOACTIVATE: i32 = 4;

    let class_name: Vec<u16> = "UnboundStartupFloorProbe\0".encode_utf16().collect();
    let window_name: Vec<u16> = "Unbound Startup Floor Probe\0".encode_utf16().collect();

    // SAFETY: 注册最小原生窗口类并创建初始隐藏窗口。
    let hwnd = unsafe {
        let h_instance = GetModuleHandleW(std::ptr::null());
        let wc = WndClassExW {
            cb_size: std::mem::size_of::<WndClassExW>() as u32,
            style: 0,
            lpfn_wnd_proc: Some(DefWindowProcW),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance,
            h_icon: 0,
            h_cursor: 0,
            hbr_background: 0,
            lpsz_menu_name: std::ptr::null(),
            lpsz_class_name: class_name.as_ptr(),
            h_icon_sm: 0,
        };
        let _ = RegisterClassExW(&wc);
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            window_name.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            args.width as i32,
            args.height as i32,
            0,
            0,
            h_instance,
            std::ptr::null_mut(),
        )
    };
    if hwnd == 0 {
        return Err(GpuError::Allocation(
            "failed to create native Win32 probe window".into(),
        ));
    }
    let window_created_ms = clock.now_ms();

    let gpu = Gpu::new(GpuConfig {
        app_name: "startup_floor_probe".into(),
        validation: false,
        instance_extensions: vec!["VK_KHR_surface".into(), "VK_KHR_win32_surface".into()],
        device_extensions: vec!["VK_KHR_swapchain".into()],
        pool_capacity: 1 << 20,
        ring_capacity: 1 << 20,
        test_gpu_mode: if args.software {
            TestGpuMode::Cpu
        } else {
            TestGpuMode::Auto
        },
        ..GpuConfig::default()
    });
    let gpu = match gpu {
        Ok(g) => g,
        Err(err) => {
            // SAFETY: `hwnd` 由本函数成功创建。
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return Err(err);
        }
    };
    let gpu_ready_ms = clock.now_ms();
    let text_ready_ms = gpu_ready_ms;
    let device_name = gpu_device_name(&gpu);

    let outcome = (|| -> Result<(f64, f64), GpuError> {
        let surface = Surface::new_win32(&gpu, hwnd)?;
        let mut swapchain = Swapchain::new(
            &gpu,
            &surface,
            args.width,
            args.height,
            &PresentConfig::from_sync_mode(
                &gpu.enabled_device_extensions,
                unbound_gpu::PresentSyncMode::Auto,
            ),
        )?;
        let acquired = swapchain.acquire(u64::MAX)?;

        let device = &gpu.device;
        let cmd_pool = unsafe {
            device
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(gpu.families.graphics)
                        .flags(vk::CommandPoolCreateFlags::TRANSIENT),
                    None,
                )
                .map_err(GpuError::from)?
        };
        let cmd = unsafe {
            device
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(cmd_pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(1),
                )
                .map_err(GpuError::from)?[0]
        };
        let fence = unsafe {
            device
                .create_fence(&vk::FenceCreateInfo::default(), None)
                .map_err(GpuError::from)?
        };

        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);

        let to_transfer = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
            .dst_stage_mask(vk::PipelineStageFlags2::CLEAR)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .image(acquired.image)
            .subresource_range(range);

        let to_present = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::BOTTOM_OF_PIPE)
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
            .image(acquired.image)
            .subresource_range(range);

        let clear = vk::ClearColorValue {
            float32: [0.09, 0.11, 0.14, 1.0],
        };

        unsafe {
            device
                .begin_command_buffer(
                    cmd,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
                .map_err(GpuError::from)?;
            device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&[to_transfer]),
            );
            device.cmd_clear_color_image(
                cmd,
                acquired.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &clear,
                &[range],
            );
            device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&[to_present]),
            );
            device.end_command_buffer(cmd).map_err(GpuError::from)?;
        }

        let first_frame_cpu_ms = clock.now_ms();

        let wait_semaphores = [acquired.available];
        let wait_stages = [vk::PipelineStageFlags::TRANSFER];
        let signal_semaphores = [acquired.render_finished];
        let submit_info = [vk::SubmitInfo::default()
            .wait_semaphores(&wait_semaphores)
            .wait_dst_stage_mask(&wait_stages)
            .command_buffers(std::slice::from_ref(&cmd))
            .signal_semaphores(&signal_semaphores)];

        unsafe {
            device
                .queue_submit(gpu.graphics_queue, &submit_info, fence)
                .map_err(GpuError::from)?;
        }
        swapchain.present(&gpu, acquired.index, acquired.render_finished)?;
        unsafe {
            device
                .wait_for_fences(&[fence], true, u64::MAX)
                .map_err(GpuError::from)?;
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        let first_present_ms = clock.now_ms();

        unsafe {
            let _ = device.device_wait_idle();
            device.destroy_fence(fence, None);
            device.destroy_command_pool(cmd_pool, None);
        }
        swapchain.destroy(&gpu);
        surface.destroy(&gpu);

        Ok((first_frame_cpu_ms, first_present_ms))
    })();

    gpu.destroy();
    // SAFETY: 表面与交换链已全部销毁，安全关闭原生窗口。
    unsafe {
        let _ = DestroyWindow(hwnd);
    }

    let (first_frame_cpu_ms, first_present_ms) = outcome?;
    let interactive_ready_ms = clock.now_ms();
    Ok(ProbeOutcome {
        mode: "windowed",
        device_name,
        main_entry_ms,
        window_created_ms,
        gpu_ready_ms,
        text_ready_ms,
        first_frame_cpu_ms,
        first_present_ms,
        interactive_ready_ms,
    })
}

fn main() {
    let mut clock = ProbeClock::new();
    let main_entry_ms = clock.now_ms();
    let args = parse_args();

    #[cfg(windows)]
    let result = if args.headless {
        run_headless_probe(args, &mut clock, main_entry_ms)
    } else {
        run_win32_windowed_probe(args, &mut clock, main_entry_ms)
    };

    #[cfg(not(windows))]
    let result = run_headless_probe(args, &mut clock, main_entry_ms);

    match result {
        Ok(outcome) => {
            println!("{}", outcome.to_json_line());
        }
        Err(err) => {
            eprintln!("startup_floor_probe failed: {err}");
            std::process::exit(1);
        }
    }
}
