use std::sync::Arc;

use unbound_gpu::{Gpu, GpuError, PresentConfig, Surface, Swapchain, Win32DCompVisualController};
use unbound_platform::{NativeWindow, Win32CompositionHook, WindowConfig, WindowRole};

#[derive(Clone, Debug)]
pub(crate) struct Win32DCompHookAdapter {
    controller: Arc<Win32DCompVisualController>,
}

impl Win32DCompHookAdapter {
    #[must_use]
    pub(crate) const fn new(controller: Arc<Win32DCompVisualController>) -> Self {
        Self { controller }
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn controller(&self) -> &Arc<Win32DCompVisualController> {
        &self.controller
    }
}

impl Win32CompositionHook for Win32DCompHookAdapter {
    fn set_visual_offset(&self, dx: f32, dy: f32) {
        let _ = self.controller.set_offset(dx, dy);
    }

    fn set_visual_opacity(&self, opacity: f32) {
        let _ = self.controller.set_opacity(opacity);
    }
}

#[must_use]
pub(crate) const fn should_enable_win32_no_redirection_bitmap(
    config: &WindowConfig,
    gpu_supports_dcomp: bool,
) -> bool {
    gpu_supports_dcomp
        && matches!(config.role, WindowRole::Standard)
        && !config.floating_policy.click_through
}

pub(crate) fn apply_win32_no_redirection_bitmap_policy(
    config: &mut WindowConfig,
    gpu_supports_dcomp: bool,
) {
    config.win32_no_redirection_bitmap =
        should_enable_win32_no_redirection_bitmap(config, gpu_supports_dcomp);
}

#[cfg(windows)]
pub(crate) fn resolve_preloaded_gpu_for_window_config(
    preloaded_gpu: Option<std::thread::JoinHandle<Result<Gpu, GpuError>>>,
    config: &mut WindowConfig,
) -> Option<Result<Gpu, GpuError>> {
    let resolved = preloaded_gpu.and_then(|handle| handle.join().ok());
    let gpu_supports_dcomp = matches!(
        resolved.as_ref(),
        Some(Ok(gpu)) if unbound_gpu::supports_win32_dcomp(gpu)
    );
    apply_win32_no_redirection_bitmap_policy(config, gpu_supports_dcomp);
    resolved
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn create_swapchain_with_dcomp_hook(
    gpu: &Gpu,
    surface: &Surface,
    window: &NativeWindow,
    width: u32,
    height: u32,
    present: &PresentConfig,
    allow_win32_dcomp: bool,
    existing_controller: Option<Arc<Win32DCompVisualController>>,
) -> Result<(Swapchain, Option<Arc<Win32DCompVisualController>>), GpuError> {
    let try_dcomp = allow_win32_dcomp && unbound_gpu::supports_win32_dcomp(gpu);
    let controller = if try_dcomp {
        Some(existing_controller.unwrap_or_else(Win32DCompVisualController::new_shared))
    } else {
        None
    };
    let swapchain = Swapchain::new_with_backend(
        gpu,
        surface,
        width,
        height,
        present,
        try_dcomp,
        controller.clone(),
    )?;
    if swapchain.is_win32_dcomp_active() {
        let active_controller = swapchain.dcomp_controller().or(controller);
        if let Some(ctrl) = active_controller {
            let adapter: Arc<dyn Win32CompositionHook> =
                Arc::new(Win32DCompHookAdapter::new(Arc::clone(&ctrl)));
            window.set_composition_hook(Some(adapter));
            return Ok((swapchain, Some(ctrl)));
        }
    }
    window.set_composition_hook(None);
    Ok((swapchain, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_platform::FloatingWindowPolicy;

    #[test]
    fn hook_adapter_forwards_offset_and_opacity_to_controller() {
        let ctrl = Win32DCompVisualController::new_shared();
        let adapter = Win32DCompHookAdapter::new(Arc::clone(&ctrl));

        adapter.set_visual_offset(-14.5, 22.0);
        assert_eq!(ctrl.current_offset(), (-14.5, 22.0));

        adapter.set_visual_offset(f32::NAN, f32::INFINITY);
        assert_eq!(ctrl.current_offset(), (0.0, 0.0));

        adapter.set_visual_opacity(0.0);
        assert!((ctrl.current_opacity() - 0.0).abs() < f32::EPSILON);

        adapter.set_visual_opacity(1.5);
        assert!((ctrl.current_opacity() - 1.0).abs() < f32::EPSILON);

        adapter.set_visual_opacity(-0.25);
        assert!((ctrl.current_opacity() - 0.0).abs() < f32::EPSILON);

        assert!(Arc::ptr_eq(adapter.controller(), &ctrl));
    }

    #[test]
    fn no_redirection_bitmap_only_enabled_for_hardware_dcomp_standard_windows() {
        let mut standard = WindowConfig::default();
        assert!(!should_enable_win32_no_redirection_bitmap(&standard, false));
        assert!(should_enable_win32_no_redirection_bitmap(&standard, true));

        standard.win32_no_redirection_bitmap = true;
        apply_win32_no_redirection_bitmap_policy(&mut standard, false);
        assert!(!standard.win32_no_redirection_bitmap);

        apply_win32_no_redirection_bitmap_policy(&mut standard, true);
        assert!(standard.win32_no_redirection_bitmap);

        let ghost = WindowConfig::default().with_role(WindowRole::Ghost);
        assert!(!should_enable_win32_no_redirection_bitmap(&ghost, true));

        let mut click_through = WindowConfig::default();
        click_through.floating_policy = FloatingWindowPolicy {
            click_through: true,
            ..FloatingWindowPolicy::default()
        };
        assert!(!should_enable_win32_no_redirection_bitmap(
            &click_through,
            true
        ));
    }
}
