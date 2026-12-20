//! lang-allow: 中文注释与文档
//! `unbound-platform` 与 `unbound-gpu` 之间的 Win32 DirectComposition (`Win32DComp`) 薄桥接层。
//!
//! 职责：
//! 1. 将 [`unbound_platform::Win32CompositionHook`] 的偏移锚定与不透明度回调转发至
//!    [`unbound_gpu::Win32DCompVisualController`]（内部在已绑定时立即 `Commit()`）。
//! 2. 统一收口建窗期 `WS_EX_NOREDIRECTIONBITMAP`（`WindowConfig::win32_no_redirection_bitmap`）
//!    的启用判据：仅在硬件 `Win32DComp` 可用且窗口为普通顶层窗（非幽灵窗、非浮窗、非纯穿透窗）
//!    时启用，软光栅（Lavapipe）或回退路径一律强制关闭。
//! 3. 创建交换链时通过 [`Swapchain::new_with_backend`] 保持同一个
//!    `Arc<Win32DCompVisualController>` 跨重建稳定复用，并按实际激活后端挂载或清除窗口钩子。

use std::sync::Arc;

use unbound_gpu::{Gpu, GpuError, PresentConfig, Surface, Swapchain, Win32DCompVisualController};
use unbound_platform::{NativeWindow, Win32CompositionHook, WindowConfig, WindowRole};

/// 将 [`Win32CompositionHook`] 回调转发至 [`Win32DCompVisualController`] 的薄适配器。
#[derive(Clone, Debug)]
pub(crate) struct Win32DCompHookAdapter {
    controller: Arc<Win32DCompVisualController>,
}

impl Win32DCompHookAdapter {
    /// 基于共享的 [`Win32DCompVisualController`] 构造适配器。
    #[must_use]
    pub(crate) const fn new(controller: Arc<Win32DCompVisualController>) -> Self {
        Self { controller }
    }

    /// 获取内部共享控制器的引用。
    #[cfg(test)]
    #[must_use]
    pub(crate) fn controller(&self) -> &Arc<Win32DCompVisualController> {
        &self.controller
    }
}

impl Win32CompositionHook for Win32DCompHookAdapter {
    fn set_visual_offset(&self, dx: f32, dy: f32) {
        // `Win32DCompVisualController::set_offset` 在已绑定时会自动执行 `SetOffsetX/Y + Commit()`。
        let _ = self.controller.set_offset(dx, dy);
    }

    fn set_visual_opacity(&self, opacity: f32) {
        // `Win32DCompVisualController::set_opacity` 在已绑定时会自动钳制并执行 `SetOpacity + Commit()`。
        let _ = self.controller.set_opacity(opacity);
    }
}

/// 判断给定建窗配置与 GPU 能力组合下是否允许启用 `WS_EX_NOREDIRECTIONBITMAP`。
///
/// 必须同时满足：
/// - GPU 已确认支持硬件 `Win32DComp`（`supports_win32_dcomp(&gpu)`）；
/// - 窗口角色为普通顶层窗（[`WindowRole::Standard`]，排除幽灵窗与浮窗）；
/// - 非纯穿透窗（`!config.floating_policy.click_through`）。
#[must_use]
pub(crate) const fn should_enable_win32_no_redirection_bitmap(
    config: &WindowConfig,
    gpu_supports_dcomp: bool,
) -> bool {
    gpu_supports_dcomp
        && matches!(config.role, WindowRole::Standard)
        && !config.floating_policy.click_through
}

/// 根据已确认的硬件 `Win32DComp` 能力覆写 `config.win32_no_redirection_bitmap`。
///
/// 即使调用方提前置 `true`，只要 `gpu_supports_dcomp` 为 `false`（如 Lavapipe 软光栅）
/// 或窗口角色不符合要求，也会被强制清零以避免黑屏/呈现失败。
pub(crate) fn apply_win32_no_redirection_bitmap_policy(
    config: &mut WindowConfig,
    gpu_supports_dcomp: bool,
) {
    config.win32_no_redirection_bitmap =
        should_enable_win32_no_redirection_bitmap(config, gpu_supports_dcomp);
}

/// 在 `CreateWindowExW` 之前收敛后台预热 `Gpu` 句柄并回填 `WS_EX_NOREDIRECTIONBITMAP` 策略。
///
/// 返回已 join 的预热 `Gpu` 结果（供后续 `resumed` 直接复用，避免重复创建 Vulkan 设备）。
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

/// 创建交换链并同步挂载或卸载窗口上的 [`Win32CompositionHook`]。
///
/// - 当 `allow_win32_dcomp` 为 `true` 且 `supports_win32_dcomp(gpu)` 为 `true` 时，
///   复用既有 `existing_controller`（或新建共享实例）传入 [`Swapchain::new_with_backend`]。
/// - 若交换链实际激活了 `Win32DComp`，则挂载 [`Win32DCompHookAdapter`] 并返回控制器；
///   若因任何原因回退至 `VulkanKhr`，则立即清空窗口钩子并返回 `None`。
///
/// # Errors
/// 透传 [`Swapchain::new_with_backend`] 返回的 [`GpuError`]。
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

        // 非有限值归零，与控制器契约一致。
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

        // 即使调用方预先置 true，非硬件 DComp 路径（如 Lavapipe）也必须强制清零。
        standard.win32_no_redirection_bitmap = true;
        apply_win32_no_redirection_bitmap_policy(&mut standard, false);
        assert!(!standard.win32_no_redirection_bitmap);

        apply_win32_no_redirection_bitmap_policy(&mut standard, true);
        assert!(standard.win32_no_redirection_bitmap);

        // 幽灵窗绝不启用 WS_EX_NOREDIRECTIONBITMAP。
        let ghost = WindowConfig::default().with_role(WindowRole::Ghost);
        assert!(!should_enable_win32_no_redirection_bitmap(&ghost, true));

        // 纯穿透浮窗绝不启用 WS_EX_NOREDIRECTIONBITMAP。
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
