//! 窗口化应用统一启动预热编排深模块（Single Source of Truth）。
//!
//! 统一收口 `window_runner`、`multi_window` 与 `unbound-ui::desktop` 三条启动路径的：
//! - 默认窗口化 Vulkan 设备扩展清单（[`WINDOWED_DEVICE_EXTENSIONS`]）与 [`default_windowed_gpu_config`]；
//! - [`StartupTrace`] 里程碑追踪初始化（`MainEntry`）；
//! - 后台 `SharedFontDb` 冷启线程；
//! - Windows 下后台 `Gpu::new` 预热与 `WS_EX_NOREDIRECTIONBITMAP`（Win32DComp）策略收敛；
//! - 首帧 Present 后延迟显窗标记（ADR-0070 零白屏保护）。

use std::path::PathBuf;
use std::thread::JoinHandle;

use unbound_gpu::{Gpu, GpuConfig, GpuError};
use unbound_platform::WindowConfig;

use crate::startup_trace::{StartupMilestone, StartupTrace};

/// 窗口化渲染器默认启用的全部 Vulkan 设备扩展（单一事实源）。
pub const WINDOWED_DEVICE_EXTENSIONS: [&str; 7] = [
    "VK_KHR_swapchain",
    "VK_EXT_swapchain_maintenance1",
    "VK_KHR_present_mode_fifo_latest_ready",
    "VK_EXT_present_mode_fifo_latest_ready",
    "VK_KHR_present_wait",
    "VK_KHR_dynamic_rendering",
    "VK_KHR_synchronization2",
];

/// 构建窗口化应用默认 [`GpuConfig`]，统一注入完整的 7 个设备扩展与可选管线缓存路径。
#[must_use]
pub fn default_windowed_gpu_config(
    app_name: &str,
    pipeline_cache_path: Option<PathBuf>,
) -> GpuConfig {
    #[cfg(windows)]
    let instance_extensions = vec![
        "VK_KHR_surface".to_owned(),
        "VK_KHR_win32_surface".to_owned(),
    ];
    #[cfg(not(windows))]
    let instance_extensions = Vec::new();

    GpuConfig {
        app_name: app_name.to_owned(),
        instance_extensions,
        device_extensions: WINDOWED_DEVICE_EXTENSIONS
            .iter()
            .map(|&ext| ext.to_owned())
            .collect(),
        pipeline_cache_path,
        ..Default::default()
    }
}

/// 窗口化应用统一启动预热结果句柄。
///
/// 由 [`prepare_startup_warmup`] 或 [`prepare_startup_warmup_with_trace`] 产出，
/// 并交接至 `WindowedRunner` 或 `MultiWindowCoordinator`，确保预热句柄不丢失、
/// 不触发双重 `Gpu::new`。
pub struct WindowedStartupWarmup {
    /// 启动期里程碑追踪器（已记录 [`StartupMilestone::MainEntry`]）。
    pub startup_trace: StartupTrace,
    /// 后台 `SharedFontDb` 冷启线程句柄。
    pub preloaded_font_db: Option<JoinHandle<()>>,
    /// 尚未 join 的后台 `Gpu::new` 预热线程句柄。
    pub preloaded_gpu: Option<JoinHandle<Result<Gpu, GpuError>>>,
    /// 已在 `CreateWindowExW` 前收敛完成的预热 `Gpu` 结果（Windows DComp 探测路径）。
    pub preloaded_gpu_ready: Option<Result<Gpu, GpuError>>,
    /// 是否启用首帧呈现后延迟显窗。
    pub deferred_show: bool,
    /// 收敛后的 `config.win32_no_redirection_bitmap` 状态（供交换链创建阶段复用）。
    pub win32_dcomp_window_enabled: bool,
}

/// 发起并收敛窗口化应用启动预热，同步回填 `config` 的显窗与 Win32DComp 策略。
///
/// 内部会自动创建 [`StartupTrace`] 并标记 [`StartupMilestone::MainEntry`]。
pub fn prepare_startup_warmup(
    config: &mut WindowConfig,
    app_name: &str,
    pipeline_cache_path: Option<PathBuf>,
) -> WindowedStartupWarmup {
    let mut startup_trace = StartupTrace::from_env_and_args();
    startup_trace.mark(StartupMilestone::MainEntry);
    prepare_startup_warmup_with_trace(startup_trace, config, app_name, pipeline_cache_path)
}

/// 复用既有 [`StartupTrace`] 发起并收敛窗口化应用启动预热。
///
/// - 后台线程并发冷启 [`unbound_text::global_shared_font_db`]；
/// - Windows 下并发预热 [`Gpu::new`]（基于 [`default_windowed_gpu_config`]），并在
///   建窗前通过 `win32_dcomp_bridge::resolve_preloaded_gpu_for_window_config` 收敛 DComp 策略；
/// - 非 Windows 路径强制关闭 `win32_no_redirection_bitmap`；
/// - 若 `config.visible` 为 `true`，置为 `false` 并记录 `deferred_show = true`（ADR-0070）。
pub fn prepare_startup_warmup_with_trace(
    startup_trace: StartupTrace,
    config: &mut WindowConfig,
    app_name: &str,
    pipeline_cache_path: Option<PathBuf>,
) -> WindowedStartupWarmup {
    let preloaded_font_db = Some(std::thread::spawn(|| {
        let _ = unbound_text::global_shared_font_db();
    }));

    #[cfg(windows)]
    let preloaded_gpu = {
        let gpu_config = default_windowed_gpu_config(app_name, pipeline_cache_path);
        Some(std::thread::spawn(move || Gpu::new(gpu_config)))
    };
    #[cfg(not(windows))]
    let preloaded_gpu = {
        let _ = (app_name, pipeline_cache_path);
        None
    };

    let deferred_show = config.visible;
    if deferred_show {
        config.visible = false;
    }

    // 仅在确认硬件 Win32DComp 能力且为普通顶层窗时启用 WS_EX_NOREDIRECTIONBITMAP；
    // 软光栅（Lavapipe）或非 Windows 路径一律禁用。
    #[cfg(windows)]
    let preloaded_gpu_ready =
        crate::win32_dcomp_bridge::resolve_preloaded_gpu_for_window_config(preloaded_gpu, config);
    #[cfg(windows)]
    let preloaded_gpu = None;

    #[cfg(not(windows))]
    let preloaded_gpu_ready = {
        crate::win32_dcomp_bridge::apply_win32_no_redirection_bitmap_policy(config, false);
        None
    };

    WindowedStartupWarmup {
        startup_trace,
        preloaded_font_db,
        preloaded_gpu,
        preloaded_gpu_ready,
        deferred_show,
        win32_dcomp_window_enabled: config.win32_no_redirection_bitmap,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_windowed_gpu_config_includes_all_device_extensions_and_cache_path() {
        let cache_path = PathBuf::from("unbound-pipeline.cache");
        let config = default_windowed_gpu_config("Unbound Test", Some(cache_path.clone()));

        assert_eq!(config.app_name, "Unbound Test");
        assert_eq!(config.pipeline_cache_path, Some(cache_path));
        assert_eq!(config.device_extensions.len(), 7);
        for ext in WINDOWED_DEVICE_EXTENSIONS {
            assert!(
                config.device_extensions.iter().any(|e| e == ext),
                "missing required device extension: {ext}"
            );
        }
        #[cfg(windows)]
        {
            assert!(
                config
                    .instance_extensions
                    .iter()
                    .any(|e| e == "VK_KHR_surface")
            );
            assert!(
                config
                    .instance_extensions
                    .iter()
                    .any(|e| e == "VK_KHR_win32_surface")
            );
        }
    }
}
