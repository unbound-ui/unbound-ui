use std::path::PathBuf;
use std::thread::JoinHandle;

use unbound_gpu::{Gpu, GpuConfig, GpuError};
use unbound_platform::WindowConfig;

use crate::startup_trace::{StartupMilestone, StartupTrace};

pub const WINDOWED_DEVICE_EXTENSIONS: [&str; 7] = [
    "VK_KHR_swapchain",
    "VK_EXT_swapchain_maintenance1",
    "VK_KHR_present_mode_fifo_latest_ready",
    "VK_EXT_present_mode_fifo_latest_ready",
    "VK_KHR_present_wait",
    "VK_KHR_dynamic_rendering",
    "VK_KHR_synchronization2",
];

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

pub struct WindowedStartupWarmup {
    pub startup_trace: StartupTrace,
    pub preloaded_font_db: Option<JoinHandle<()>>,
    pub preloaded_gpu: Option<JoinHandle<Result<Gpu, GpuError>>>,
    pub preloaded_gpu_ready: Option<Result<Gpu, GpuError>>,
    pub deferred_show: bool,
    pub win32_dcomp_window_enabled: bool,
}

pub fn prepare_startup_warmup(
    config: &mut WindowConfig,
    app_name: &str,
    pipeline_cache_path: Option<PathBuf>,
) -> WindowedStartupWarmup {
    let mut startup_trace = StartupTrace::from_env_and_args();
    startup_trace.mark(StartupMilestone::MainEntry);
    prepare_startup_warmup_with_trace(startup_trace, config, app_name, pipeline_cache_path)
}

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
