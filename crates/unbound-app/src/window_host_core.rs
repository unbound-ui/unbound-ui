//! 单窗口运行器（[`crate::window_runner::WindowedRunner`]）与多窗口协调器
//! （[`crate::multi_window::WindowContext`]）共享的宿主核心逻辑。
//!
//! 本模块按三层职责收敛两套窗口宿主原本镜像维护的平台、GPU 与生命周期代码：
//!
//! 1. **无状态平台辅助与输入转译**：唤醒桥接、表面合成 alpha 解析、按键/指针/修饰键映射、
//!    实例扩展派生与系统 DPI 同步；
//! 2. **每窗 GPU 资源同步 Ops 管线与 Vulkan 销毁**（[`WindowGpuOpsContext`]）：外部纹理、
//!    视频表面、零拷贝模糊、3D 视口同步、BC7/瓦片图集与按策略分流的窗口级资源释放；
//! 3. **3D 视口工厂、外观同步与节流/延迟复显状态机**：视口通道注册、外观账本应用与
//!    最小化/可见性/遮挡/延迟复显流转。

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_asset::{
    AssetId, AtlasPageId, BC7_ATLAS_PAGE_SIZE, CompressedTexturePayload,
    decode_bc7_to_rgba8_fallback,
};
use unbound_gpu::debug::is_device_lost;
use unbound_gpu::device::Gpu;
use unbound_gpu::surface::{Surface, Swapchain};
use unbound_gpu::swapchain::CompositeAlphaMode;
use unbound_gpu::{ManagedExternalTextureDesc, Renderer};
use unbound_input::PointerButton;
use unbound_platform::backend::Flow;
use unbound_platform::win32_frame::WindowBackdropMaterial;
use unbound_platform::window::{
    Modifiers, MouseButton, PlatformEvent, PlatformKey, PlatformState, SurfaceAlpha,
    SystemSessionEvent, WindowConfig,
};
use unbound_platform::{
    FloatingLiveSync, FramePacer, NativeWindow, PendingShieldLiveSync, PopupWindowConfig, WindowId,
};
use unbound_widgets::ContextKey;

use crate::appearance::{AppearanceCaps, AppearanceDiff, AppearanceIntent, WindowAppearance};
use crate::theme_driver::ThemeTransitionDriver;
use crate::{
    AppKey, AppRuntime, Application, Bc7GpuOp, DirtyFlags, ExternalTextureHandle,
    ExternalTextureOp, ManagedExternalTextureOp, Modifiers as AppModifiers, TileAtlasOp,
    VideoSurfaceOp,
};
use unbound_theme::ThemeKind;

// ============================================================================
// 第 1 层：无状态平台辅助与输入转译
// ============================================================================

/// 将平台后端唤醒闭包适配为运行时 [`crate::AppWaker`] 的桥接器。
pub(crate) struct SignalWaker(pub(crate) Arc<dyn Fn() + Send + Sync>);

impl core::fmt::Debug for SignalWaker {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("SignalWaker")
    }
}

impl crate::AppWaker for SignalWaker {
    fn wake(&self) {
        (self.0)();
    }
}

/// 计算本帧传入 `tick_with_clock` 的动画推进时长（秒）。
///
/// 窗口处于连续动画态（`was_animating == true`）时沿用 `0.1s` 上限防止卡顿帧过冲；
/// 窗口从静息态（`was_animating == false`）被点击或键盘事件唤醒重绘时，`raw_dt` 可能达数秒，
/// 将其钳制在单帧 `1.0 / 60.0` 秒以内，避免首帧直接吃掉短时长过渡动画的大半行程，
/// 同时保留 `raw_dt > 0.0` 时 `dt > 0.0` 以确保 `tick_with_clock` 正确置位 `last_tick_app_animating`。
#[must_use]
pub(crate) fn resolve_frame_anim_dt(raw_dt: f32, was_animating: bool) -> f32 {
    const ACTIVE_MAX_DT: f32 = 0.1;
    const IDLE_WAKE_MAX_DT: f32 = 1.0 / 60.0;
    let limit = if was_animating {
        ACTIVE_MAX_DT
    } else {
        IDLE_WAKE_MAX_DT
    };
    if raw_dt.is_nan() {
        0.0
    } else {
        raw_dt.clamp(0.0, limit)
    }
}

/// 按表面能力解析交换链合成方式。
///
/// 请求预乘 alpha 但驱动不支持时回退为不透明：宁可窗口不透明，也不能让内容以
/// 未定义的 alpha 语义参与合成。回退只影响观感（原生材质被内容盖住），不会让
/// 窗口变成「透明却没有材质」的空壳。
/// 按表面能力与设备类型解析交换链合成方式（纯逻辑，便于跨平台单元测试）。
///
/// 软件光栅器（如 Windows 下的 Mesa Lavapipe / `VK_PHYSICAL_DEVICE_TYPE_CPU`）通过 GDI WSI
/// 呈现帧缓冲，重定向表面 alpha 通道恒为 0；强制回退为 `CompositeAlphaMode::Opaque`。
#[must_use]
pub(crate) const fn resolve_effective_composite_alpha(
    requested: SurfaceAlpha,
    surface_supports_premultiplied: bool,
    is_software_rasterizer: bool,
) -> CompositeAlphaMode {
    if is_software_rasterizer {
        return CompositeAlphaMode::Opaque;
    }
    match requested {
        SurfaceAlpha::Opaque => CompositeAlphaMode::Opaque,
        SurfaceAlpha::PreMultiplied => {
            if surface_supports_premultiplied {
                CompositeAlphaMode::PreMultiplied
            } else {
                CompositeAlphaMode::Opaque
            }
        }
    }
}

/// 计算安装自定义边框子类前是否应预标记 DWM 全客户区后景扩展。
///
/// 仅当意图为非 `None` 材质、交换链实际启用预乘 Alpha 且非软件光栅器时返回 `Some(material)`；
/// 否则返回 `None`，避免在不支持预乘、已关闭材质或软光栅环境下写入 `(-1,-1,-1,-1)` 玻璃边距。
#[must_use]
pub(crate) const fn resolve_initial_backdrop_extension(
    runtime_backdrop: Option<WindowBackdropMaterial>,
    config_backdrop: Option<WindowBackdropMaterial>,
    premultiplied_surface: bool,
    is_software_rasterizer: bool,
) -> Option<WindowBackdropMaterial> {
    if is_software_rasterizer || !premultiplied_surface {
        return None;
    }
    let effective = match runtime_backdrop {
        Some(material) => Some(material),
        None => config_backdrop,
    };
    match effective {
        Some(WindowBackdropMaterial::None) | None => None,
        other => other,
    }
}

pub(crate) fn resolve_composite_alpha(
    requested: SurfaceAlpha,
    surface: &Surface,
    gpu: &Gpu,
) -> CompositeAlphaMode {
    let surface_supports_premultiplied = match requested {
        SurfaceAlpha::Opaque => false,
        SurfaceAlpha::PreMultiplied => surface.supports_premultiplied_alpha(gpu).unwrap_or(false),
    };
    resolve_effective_composite_alpha(
        requested,
        surface_supports_premultiplied,
        gpu.is_software_rasterizer(),
    )
}

/// 将平台按键翻译为运行时的 [`AppKey`] 词汇表。
pub(crate) fn translate_app_key(key: &PlatformKey) -> AppKey {
    match key {
        PlatformKey::Named(name) => match name.as_str() {
            "Tab" => AppKey::Tab,
            "Escape" => AppKey::Escape,
            "Enter" => AppKey::Enter,
            "Backspace" => AppKey::Backspace,
            "Delete" => AppKey::Delete,
            "ArrowLeft" => AppKey::Left,
            "ArrowRight" => AppKey::Right,
            "ArrowUp" => AppKey::Up,
            "ArrowDown" => AppKey::Down,
            "Home" => AppKey::Home,
            "End" => AppKey::End,
            "PageUp" => AppKey::PageUp,
            "PageDown" => AppKey::PageDown,
            "Insert" => AppKey::Insert,
            "ContextMenu" => AppKey::ContextMenu,
            "CapsLock" => AppKey::CapsLock,
            "Copy" => AppKey::Copy,
            "Cut" => AppKey::Cut,
            "Paste" => AppKey::Paste,
            "Undo" => AppKey::Undo,
            "Redo" => AppKey::Redo,
            " " | "Space" => AppKey::Space,
            other => match other.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
                Some(number) if other.len() > 1 && (1..=24).contains(&number) => AppKey::F(number),
                _ => other
                    .chars()
                    .next()
                    .map_or(AppKey::Character('\0'), AppKey::Character),
            },
        },
        PlatformKey::Character(text) => text
            .chars()
            .next()
            .map_or(AppKey::Character('\0'), AppKey::Character),
        PlatformKey::Other(_) => AppKey::Character('\0'),
    }
}

/// 从平台按键事件提取应投递给 `AppEvent::Text` 的可打印文本。
///
/// 带 `Ctrl`、`Alt` 或 `Meta` 修饰、空串以及包含控制字符的输入一律返回 `None`；
/// `Shift` 修饰予以保留以支持大写字母与上档符号（如 `!@#_`），并将命名空格键归一化为 `" "`。
pub(crate) fn platform_key_text_input(key: &PlatformKey, modifiers: AppModifiers) -> Option<&str> {
    if modifiers.ctrl || modifiers.alt || modifiers.meta {
        return None;
    }
    match key {
        PlatformKey::Character(text) if !text.is_empty() && !text.chars().any(char::is_control) => {
            Some(text.as_str())
        }
        PlatformKey::Named(name) if matches!(name.as_str(), "Space" | " ") => Some(" "),
        _ => None,
    }
}

/// 将单次平台键盘事件投递至 [`AppRuntime`]，并在按键未被消费且非 IME 预编辑态时补发可打印文本。
///
/// 若 `key_with_repeat_consumed` 已被快捷键、DevTools 或内置控件（如 `AddressBar` / `PasswordBox`）
/// 消费，则不再调用 `runtime.text`，确保每个字符在整条链路上恰好插入一次。
pub(crate) fn dispatch_platform_key_input<A: Application>(
    runtime: &mut AppRuntime<A>,
    key: &PlatformKey,
    pressed: bool,
    modifiers: AppModifiers,
    repeat: bool,
) -> DirtyFlags {
    let app_k = translate_app_key(key);
    let (mut flags, consumed) = runtime.key_with_repeat_consumed(app_k, pressed, modifiers, repeat);
    if pressed
        && !consumed
        && !runtime.ime_preedit_active()
        && let Some(text) = platform_key_text_input(key, modifiers)
    {
        flags = flags.merge(runtime.text(text));
    }
    flags
}

/// 将平台鼠标按键映射为运行时的 [`PointerButton`]。
pub(crate) fn translate_pointer_button(button: MouseButton) -> Option<PointerButton> {
    match button {
        MouseButton::Left => Some(PointerButton::Left),
        MouseButton::Right => Some(PointerButton::Right),
        MouseButton::Middle => Some(PointerButton::Middle),
        MouseButton::Back | MouseButton::Other(1) => Some(PointerButton::Back),
        MouseButton::Forward | MouseButton::Other(2) => Some(PointerButton::Forward),
        MouseButton::Other(_) => None,
    }
}

/// 将平台修饰键位集合转换为运行时的 [`AppModifiers`]。
pub(crate) fn translate_modifiers(m: Modifiers) -> AppModifiers {
    AppModifiers {
        shift: m.shift,
        ctrl: m.control,
        alt: m.alt,
        meta: m.meta,
    }
}

/// 派生窗口呈现所需的实例扩展。
///
/// 平台相关的一半（Windows 上是 `VK_KHR_win32_surface`，X11 上是
/// `VK_KHR_xcb_surface` …）只能从窗口的*显示*句柄取得：缺少它时
/// `vkCreateWin32SurfaceKHR` 会是无法解析的函数指针；缺少 `VK_KHR_surface`
/// 则使 `VK_KHR_swapchain` 成为非法设备扩展
/// （`VUID-vkCreateDevice-ppEnabledExtensionNames-01387`）。若把这一对硬编码，
/// 运行器将只能在 Windows 工作，因此改为派生，与 `apps/showcase` 保持一致。
pub(crate) fn window_instance_extensions(window: &NativeWindow) -> Result<Vec<String>, String> {
    use raw_window_handle::HasDisplayHandle;

    let handle = window
        .display_handle()
        .map_err(|error| format!("window has no native display handle: {error}"))?;
    Ok(
        unbound_gpu::surface_extensions::required_instance_extensions(handle.as_raw())
            .into_iter()
            .map(str::to_owned)
            .collect(),
    )
}

/// 将平台按键映射为自绘托盘菜单支持的 [`ContextKey`]。
pub(crate) fn translate_tray_context_key(key: &PlatformKey) -> Option<ContextKey> {
    match key {
        PlatformKey::Named(name) => match name.as_str() {
            "ArrowUp" => Some(ContextKey::Up),
            "ArrowDown" => Some(ContextKey::Down),
            "ArrowLeft" => Some(ContextKey::Left),
            "ArrowRight" => Some(ContextKey::Right),
            "Enter" => Some(ContextKey::Enter),
            "Escape" => Some(ContextKey::Escape),
            _ => None,
        },
        PlatformKey::Character(_) | PlatformKey::Other(_) => None,
    }
}

/// 同步窗口当前系统 DPI 缩放因子（`os_scale`）。
pub(crate) fn sync_os_scale(os_scale: &mut f32, window: &NativeWindow) -> f32 {
    let raw = window.scale_factor() as f32;
    if raw.is_finite() && raw > 0.0 {
        *os_scale = raw.clamp(0.5, 4.0);
    }
    *os_scale
}

// ============================================================================
// 第 2 层：每窗 GPU 资源同步 Ops 管线与 Vulkan 销毁
// ============================================================================

/// 已上传至当前渲染器的外部纹理句柄映射：`handle -> (slot, width, height, srgb, filter, address_mode)`。
pub(crate) type ExternalGpuSlotMap = FxHashMap<
    ExternalTextureHandle,
    (
        u32,
        u32,
        u32,
        bool,
        unbound_gpu::ExternalTextureFilter,
        unbound_gpu::TextureAddressMode,
    ),
>;

/// 窗口级 Vulkan 资源销毁时的设备同步与图集回收策略。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VulkanWaitStrategy {
    /// 单窗口销毁路径：等待整个队列空闲后再销毁交换链与表面。
    DeviceWaitIdle,
    /// 多窗口共享设备销毁路径：等待本窗口全部在飞帧围栏退役并同步图形/呈现队列空闲
    /// （确保 `vkQueuePresentKHR` 对信号量与 `VkSwapchainKHR` 的队列引用以及无围栏异步上传全部退役），
    /// 同时释放本窗口独立 `AtlasSet`，避免调用全局 `vkDeviceWaitIdle` 阻塞专用传输队列。
    PerWindowFenceAndFreeAtlases,
}

/// 每窗 GPU 资源同步上下文：借用单窗运行器或多窗上下文的资产与渲染状态以执行共享 Ops 管线。
/// 已登记的 3D 视口自定义 Pass 工厂条目（附带可选逻辑视口 ID 以支持运行期按 ID 注销）。
pub(crate) struct RegisteredViewportPassFactory {
    pub(crate) id: Option<unbound_gpu::ViewportId>,
    pub(crate) factory: crate::window_runner::ViewportPassFactory,
}

pub(crate) struct WindowGpuOpsContext<'a, A: Application> {
    pub(crate) runtime: &'a mut AppRuntime<A>,
    pub(crate) renderer: &'a mut Option<Renderer>,
    pub(crate) external_gpu_slots: &'a mut ExternalGpuSlotMap,
    pub(crate) bound_snapshots: &'a mut FxHashMap<
        ExternalTextureHandle,
        std::sync::Arc<unbound_gpu::SharedSnapshotTexture>,
    >,
    pub(crate) blur_tracker: &'a mut unbound_gpu::TextureBlurSlotTracker,
    pub(crate) bc7_fallback_pages: &'a mut FxHashMap<AtlasPageId, (u32, Vec<u8>)>,
    pub(crate) bc7_fallback_standalone: &'a mut FxHashMap<AssetId, u32>,
    pub(crate) viewport_pass_factories: &'a mut Vec<RegisteredViewportPassFactory>,
}

impl<A: Application> WindowGpuOpsContext<'_, A> {
    /// 消费本帧外部 RGBA8 纹理上传、原地更新、采样器变更与释放操作。
    ///
    /// 返回 `true` 表示上传或更新过程中捕获到 `DeviceLost`，调用方应短路并触发设备恢复。
    pub(crate) fn process_external_texture_ops(
        &mut self,
        ops: Vec<ExternalTextureOp>,
        window: &NativeWindow,
    ) -> bool {
        if ops.is_empty() {
            return false;
        }
        let Some(renderer) = self.renderer.as_mut() else {
            return false;
        };
        let mut needs_redraw = false;
        for op in ops {
            match op {
                ExternalTextureOp::Upload {
                    handle,
                    width,
                    height,
                    srgb,
                    filter,
                    address_mode,
                    rgba,
                } => {
                    let desc = ManagedExternalTextureDesc::new(width, height, srgb)
                        .with_filter(filter)
                        .with_address_mode(address_mode);
                    match renderer.upload_external_rgba8(desc, &rgba) {
                        Ok(slot) => {
                            self.external_gpu_slots
                                .insert(handle, (slot, width, height, srgb, filter, address_mode));
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Ok(slot));
                            needs_redraw = true;
                        }
                        Err(error) => {
                            let lost = is_device_lost(&error);
                            if lost {
                                log::error!(
                                    "[unbound-app] Could not upload external texture {handle:?} ({width}x{height}): {error:?}"
                                );
                            } else {
                                log::warn!(
                                    "[unbound-app] Could not upload external texture {handle:?} ({width}x{height}): {error:?}"
                                );
                            }
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Err(format!("{error:?}")));
                            if lost {
                                return true;
                            }
                            needs_redraw = true;
                        }
                    }
                }
                ExternalTextureOp::Update {
                    handle,
                    width,
                    height,
                    rgba,
                } => {
                    let Some((slot, cur_w, cur_h, srgb, filter, address_mode)) =
                        self.external_gpu_slots.get(&handle).copied()
                    else {
                        eprintln!(
                            "[unbound-app] Skipping update for unbound external texture {handle:?}"
                        );
                        continue;
                    };
                    if cur_w == width && cur_h == height {
                        if let Err(error) = renderer.update_external_rgba8(slot, &rgba) {
                            let lost = is_device_lost(&error);
                            if lost {
                                log::error!(
                                    "[unbound-app] Could not update external texture {handle:?} (slot {slot}): {error:?}"
                                );
                            } else {
                                log::warn!(
                                    "[unbound-app] Could not update external texture {handle:?} (slot {slot}): {error:?}"
                                );
                            }
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Err(format!("{error:?}")));
                            if lost {
                                return true;
                            }
                        }
                    } else {
                        for blur_slot in self.blur_tracker.remove_all_for_source(slot) {
                            let _ = renderer.destroy_external_texture(blur_slot);
                        }
                        self.runtime
                            .asset_hub_mut()
                            .clear_blurred_texture_slots_for_source(slot);
                        if let Err(error) = renderer.destroy_external_texture(slot) {
                            eprintln!(
                                "[unbound-app] Could not destroy resized external texture {handle:?} (slot {slot}): {error:?}"
                            );
                        }
                        self.external_gpu_slots.remove(&handle);
                        let desc = ManagedExternalTextureDesc::new(width, height, srgb)
                            .with_filter(filter)
                            .with_address_mode(address_mode);
                        match renderer.upload_external_rgba8(desc, &rgba) {
                            Ok(new_slot) => {
                                self.external_gpu_slots.insert(
                                    handle,
                                    (new_slot, width, height, srgb, filter, address_mode),
                                );
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_external_texture_slot(handle, Ok(new_slot));
                            }
                            Err(error) => {
                                let lost = is_device_lost(&error);
                                if lost {
                                    log::error!(
                                        "[unbound-app] Could not re-upload resized external texture {handle:?} ({width}x{height}): {error:?}"
                                    );
                                } else {
                                    log::warn!(
                                        "[unbound-app] Could not re-upload resized external texture {handle:?} ({width}x{height}): {error:?}"
                                    );
                                }
                                self.runtime.asset_hub_mut().commit_external_texture_slot(
                                    handle,
                                    Err(format!("{error:?}")),
                                );
                                if lost {
                                    return true;
                                }
                            }
                        }
                    }
                    needs_redraw = true;
                }
                ExternalTextureOp::SetSampler {
                    handle,
                    filter,
                    address_mode,
                } => {
                    if let Some(entry) = self.external_gpu_slots.get_mut(&handle) {
                        let slot = entry.0;
                        if let Err(error) =
                            renderer.set_external_texture_sampler(slot, filter, address_mode)
                        {
                            eprintln!(
                                "[unbound-app] Could not update sampler for external texture {handle:?} (slot {slot}): {error:?}"
                            );
                        } else {
                            entry.4 = filter;
                            entry.5 = address_mode;
                            needs_redraw = true;
                        }
                    }
                }
                ExternalTextureOp::Release { handle } => {
                    if let Some((slot, _, _, _, _, _)) = self.external_gpu_slots.remove(&handle) {
                        for blur_slot in self.blur_tracker.remove_all_for_source(slot) {
                            let _ = renderer.destroy_external_texture(blur_slot);
                        }
                        self.runtime
                            .asset_hub_mut()
                            .clear_blurred_texture_slots_for_source(slot);
                        if let Err(error) = renderer.destroy_external_texture(slot) {
                            eprintln!(
                                "[unbound-app] Could not destroy external texture {handle:?} (slot {slot}): {error:?}"
                            );
                        }
                    }
                }
            }
        }
        if needs_redraw {
            self.runtime.invalidate();
            window.request_redraw();
        }
        false
    }

    /// 消费本帧通用外部纹理（HDR/R32F/Mipmap/Win32/外部视图）上传、更新、导入、注册与释放操作。
    ///
    /// 返回 `true` 表示上传、更新或导入过程中捕获到 `DeviceLost`，调用方应短路并触发设备恢复。
    pub(crate) fn process_managed_external_texture_ops(
        &mut self,
        ops: Vec<ManagedExternalTextureOp>,
        window: &NativeWindow,
    ) -> bool {
        use ash::vk::Handle as _;

        if ops.is_empty() {
            return false;
        }
        let Some(renderer) = self.renderer.as_mut() else {
            return false;
        };
        let mut needs_redraw = false;
        let mut needs_paint_only = false;
        for op in ops {
            match op {
                ManagedExternalTextureOp::Upload { handle, desc, data } => {
                    match renderer.upload_external_texture(desc, &data) {
                        Ok(slot) => {
                            self.external_gpu_slots.insert(
                                handle,
                                (
                                    slot,
                                    desc.width,
                                    desc.height,
                                    desc.srgb,
                                    desc.filter,
                                    desc.address_mode,
                                ),
                            );
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Ok(slot));
                            needs_redraw = true;
                        }
                        Err(error) => {
                            let lost = is_device_lost(&error);
                            if lost {
                                log::error!(
                                    "[unbound-app] Could not upload managed external texture {handle:?} ({}x{}): {error:?}",
                                    desc.width,
                                    desc.height
                                );
                            } else {
                                log::warn!(
                                    "[unbound-app] Could not upload managed external texture {handle:?} ({}x{}): {error:?}",
                                    desc.width,
                                    desc.height
                                );
                            }
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Err(format!("{error:?}")));
                            if lost {
                                return true;
                            }
                            needs_redraw = true;
                        }
                    }
                }
                ManagedExternalTextureOp::Update { handle, desc, data } => {
                    let Some((slot, _, _, _, _, _)) = self.external_gpu_slots.get(&handle).copied()
                    else {
                        eprintln!(
                            "[unbound-app] Skipping update for unbound managed external texture {handle:?}"
                        );
                        continue;
                    };
                    let same_layout =
                        renderer
                            .managed_external_texture_desc(slot)
                            .is_some_and(|cur| {
                                cur.width == desc.width
                                    && cur.height == desc.height
                                    && cur.format == desc.format
                                    && cur.mip_levels == desc.mip_levels
                            });
                    if same_layout {
                        if let Err(error) = renderer.update_external_texture(slot, &data) {
                            let lost = is_device_lost(&error);
                            if lost {
                                log::error!(
                                    "[unbound-app] Could not update managed external texture {handle:?} (slot {slot}): {error:?}"
                                );
                            } else {
                                log::warn!(
                                    "[unbound-app] Could not update managed external texture {handle:?} (slot {slot}): {error:?}"
                                );
                            }
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Err(format!("{error:?}")));
                            if lost {
                                return true;
                            }
                        }
                    } else {
                        for blur_slot in self.blur_tracker.remove_all_for_source(slot) {
                            let _ = renderer.release_external_texture(blur_slot);
                        }
                        self.runtime
                            .asset_hub_mut()
                            .clear_blurred_texture_slots_for_source(slot);
                        if let Err(error) = renderer.release_external_texture(slot) {
                            eprintln!(
                                "[unbound-app] Could not release resized managed external texture {handle:?} (slot {slot}): {error:?}"
                            );
                        }
                        self.external_gpu_slots.remove(&handle);
                        match renderer.upload_external_texture(desc, &data) {
                            Ok(new_slot) => {
                                self.external_gpu_slots.insert(
                                    handle,
                                    (
                                        new_slot,
                                        desc.width,
                                        desc.height,
                                        desc.srgb,
                                        desc.filter,
                                        desc.address_mode,
                                    ),
                                );
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_external_texture_slot(handle, Ok(new_slot));
                            }
                            Err(error) => {
                                let lost = is_device_lost(&error);
                                if lost {
                                    log::error!(
                                        "[unbound-app] Could not re-upload resized managed external texture {handle:?} ({}x{}): {error:?}",
                                        desc.width,
                                        desc.height
                                    );
                                } else {
                                    log::warn!(
                                        "[unbound-app] Could not re-upload resized managed external texture {handle:?} ({}x{}): {error:?}",
                                        desc.width,
                                        desc.height
                                    );
                                }
                                self.runtime.asset_hub_mut().commit_external_texture_slot(
                                    handle,
                                    Err(format!("{error:?}")),
                                );
                                if lost {
                                    return true;
                                }
                            }
                        }
                    }
                    needs_redraw = true;
                }
                ManagedExternalTextureOp::ImportWin32 { handle, desc } => {
                    match renderer.import_external_image_win32(desc) {
                        Ok(imported) => {
                            let slot = imported.bindless_slot;
                            self.external_gpu_slots.insert(
                                handle,
                                (
                                    slot,
                                    desc.width,
                                    desc.height,
                                    false,
                                    unbound_gpu::ExternalTextureFilter::Linear,
                                    unbound_gpu::TextureAddressMode::ClampToEdge,
                                ),
                            );
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Ok(slot));
                            needs_redraw = true;
                        }
                        Err(error) => {
                            let lost = is_device_lost(&error);
                            if lost {
                                log::error!(
                                    "[unbound-app] Could not import Win32 external texture {handle:?} ({}x{}): {error:?}",
                                    desc.width,
                                    desc.height
                                );
                            } else {
                                log::warn!(
                                    "[unbound-app] Could not import Win32 external texture {handle:?} ({}x{}): {error:?}",
                                    desc.width,
                                    desc.height
                                );
                            }
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Err(format!("{error:?}")));
                            if lost {
                                return true;
                            }
                            needs_redraw = true;
                        }
                    }
                }
                ManagedExternalTextureOp::RegisterView {
                    handle,
                    raw_image_view,
                    raw_sampler,
                    width,
                    height,
                } => {
                    if raw_image_view == 0 || raw_sampler == 0 {
                        self.runtime.asset_hub_mut().commit_external_texture_slot(
                            handle,
                            Err("null Vulkan image view or sampler handle".to_string()),
                        );
                        needs_redraw = true;
                        continue;
                    }
                    let view = ash::vk::ImageView::from_raw(raw_image_view);
                    let sampler = ash::vk::Sampler::from_raw(raw_sampler);
                    match renderer.register_external_texture(view, sampler) {
                        Ok(slot) => {
                            self.external_gpu_slots.insert(
                                handle,
                                (
                                    slot,
                                    width,
                                    height,
                                    false,
                                    unbound_gpu::ExternalTextureFilter::Linear,
                                    unbound_gpu::TextureAddressMode::ClampToEdge,
                                ),
                            );
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Ok(slot));
                            needs_redraw = true;
                        }
                        Err(error) => {
                            let lost = is_device_lost(&error);
                            if lost {
                                log::error!(
                                    "[unbound-app] Could not register external texture view {handle:?} ({width}x{height}): {error:?}"
                                );
                            } else {
                                log::warn!(
                                    "[unbound-app] Could not register external texture view {handle:?} ({width}x{height}): {error:?}"
                                );
                            }
                            self.runtime
                                .asset_hub_mut()
                                .commit_external_texture_slot(handle, Err(format!("{error:?}")));
                            if lost {
                                return true;
                            }
                            needs_redraw = true;
                        }
                    }
                }
                ManagedExternalTextureOp::BindSnapshot {
                    handle,
                    snapshot_id,
                    width,
                    height,
                    in_place,
                } => {
                    let Some(snapshot) = self
                        .runtime
                        .asset_hub_mut()
                        .take_pending_snapshot(snapshot_id)
                    else {
                        self.runtime.asset_hub_mut().commit_external_texture_slot(
                            handle,
                            Err("missing pending shared snapshot texture".to_string()),
                        );
                        needs_redraw = true;
                        continue;
                    };
                    if in_place && let Some(entry) = self.external_gpu_slots.get_mut(&handle) {
                        let slot = entry.0;
                        match renderer.rebind_external_texture(
                            slot,
                            snapshot.view(),
                            snapshot.sampler(),
                        ) {
                            Ok(()) => {
                                entry.1 = width;
                                entry.2 = height;
                                if let Some(old_snap) =
                                    self.bound_snapshots.insert(handle, snapshot)
                                {
                                    crate::snapshot_cache_pool::SnapshotCachePool::retire_arc_to_renderer(
                            renderer, old_snap,
                        );
                                }
                                for blur_slot in self.blur_tracker.remove_all_for_source(slot) {
                                    let _ = renderer.release_external_texture(blur_slot);
                                }
                                self.runtime
                                    .asset_hub_mut()
                                    .clear_blurred_texture_slots_for_source(slot);
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_external_texture_slot(handle, Ok(slot));
                                needs_paint_only = true;
                            }
                            Err(error) => {
                                crate::snapshot_cache_pool::SnapshotCachePool::retire_arc_to_renderer(renderer, snapshot);
                                eprintln!(
                                    "[unbound-app] Could not rebind snapshot texture {handle:?} (slot {slot}): {error:?}"
                                );
                                self.runtime.asset_hub_mut().commit_external_texture_slot(
                                    handle,
                                    Err(format!("{error:?}")),
                                );
                                if is_device_lost(&error) {
                                    return true;
                                }
                                needs_redraw = true;
                            }
                        }
                    } else {
                        match renderer
                            .register_external_texture(snapshot.view(), snapshot.sampler())
                        {
                            Ok(slot) => {
                                self.external_gpu_slots.insert(
                                    handle,
                                    (
                                        slot,
                                        width,
                                        height,
                                        false,
                                        unbound_gpu::ExternalTextureFilter::Linear,
                                        unbound_gpu::TextureAddressMode::ClampToEdge,
                                    ),
                                );
                                if let Some(old_snap) =
                                    self.bound_snapshots.insert(handle, snapshot)
                                {
                                    crate::snapshot_cache_pool::SnapshotCachePool::retire_arc_to_renderer(
                            renderer, old_snap,
                        );
                                }
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_external_texture_slot(handle, Ok(slot));
                                needs_redraw = true;
                            }
                            Err(error) => {
                                crate::snapshot_cache_pool::SnapshotCachePool::retire_arc_to_renderer(renderer, snapshot);
                                eprintln!(
                                    "[unbound-app] Could not register snapshot texture {handle:?} ({width}x{height}): {error:?}"
                                );
                                self.runtime.asset_hub_mut().commit_external_texture_slot(
                                    handle,
                                    Err(format!("{error:?}")),
                                );
                                if is_device_lost(&error) {
                                    return true;
                                }
                                needs_redraw = true;
                            }
                        }
                    }
                }
                ManagedExternalTextureOp::Release { handle } => {
                    if let Some(old_snap) = self.bound_snapshots.remove(&handle) {
                        crate::snapshot_cache_pool::SnapshotCachePool::retire_arc_to_renderer(
                            renderer, old_snap,
                        );
                    }
                    if let Some((slot, _, _, _, _, _)) = self.external_gpu_slots.remove(&handle) {
                        for blur_slot in self.blur_tracker.remove_all_for_source(slot) {
                            let _ = renderer.release_external_texture(blur_slot);
                        }
                        self.runtime
                            .asset_hub_mut()
                            .clear_blurred_texture_slots_for_source(slot);
                        if let Err(error) = renderer.release_external_texture(slot) {
                            eprintln!(
                                "[unbound-app] Could not release managed external texture {handle:?} (slot {slot}): {error:?}"
                            );
                        }
                    }
                }
            }
        }
        if needs_redraw {
            self.runtime.invalidate();
            window.request_redraw();
        } else if needs_paint_only {
            self.runtime.invalidate_paint();
            window.request_redraw();
        }
        false
    }

    /// 消费本帧视频表面上传、离屏驱逐与主动释放操作，并将分配结果回写至 `AssetHub`。
    ///
    /// 返回 `true` 表示上传过程中捕获到 `DeviceLost`，调用方应短路并触发设备恢复。
    pub(crate) fn process_video_surface_ops(
        &mut self,
        ops: Vec<VideoSurfaceOp>,
        mut texture_blurs: Option<&mut [crate::TextureBlurRequest]>,
        window: &NativeWindow,
    ) -> bool {
        if ops.is_empty() {
            return false;
        }
        let Some(renderer) = self.renderer.as_mut() else {
            return false;
        };
        let mut needs_redraw = false;
        for op in ops {
            match op {
                VideoSurfaceOp::UploadFrame {
                    handle,
                    frame,
                    target_slot,
                } => match renderer.upload_video_frame(target_slot, &frame) {
                    Ok(result) => {
                        let old_slot = self.runtime.asset_hub_mut().commit_video_surface_slot(
                            handle,
                            result.slot,
                            frame.width,
                            frame.height,
                            frame.format,
                            result.vram_bytes,
                        );
                        if let Some(stale_slot) = old_slot {
                            for blur_slot in self.blur_tracker.remove_all_for_source(stale_slot) {
                                let _ = renderer.destroy_external_texture(blur_slot);
                            }
                            self.runtime
                                .asset_hub_mut()
                                .clear_blurred_texture_slots_for_source(stale_slot);
                            if stale_slot != result.slot {
                                self.runtime.redirect_blur_primitive_targets_source(
                                    stale_slot,
                                    result.slot,
                                );
                                if let Some(requests) = texture_blurs.as_deref_mut() {
                                    let new_gen = self
                                        .runtime
                                        .asset_hub()
                                        .source_slot_generation(result.slot);
                                    for req in requests.iter_mut() {
                                        if req.source_slot == stale_slot {
                                            req.source_slot = result.slot;
                                            req.width = frame.width;
                                            req.height = frame.height;
                                            req.source_generation = new_gen;
                                        }
                                    }
                                }
                            }
                            if let Err(error) = renderer.destroy_video_surface(stale_slot) {
                                eprintln!(
                                    "[unbound-app] Could not destroy previous video surface {handle:?} (slot {stale_slot}): {error:?}"
                                );
                            }
                        }
                        if target_slot != Some(result.slot) {
                            needs_redraw = true;
                        }
                    }
                    Err(error) => {
                        let lost = is_device_lost(&error);
                        if lost {
                            log::error!(
                                "[unbound-app] Could not upload video frame for {handle:?} ({}x{}): {error:?}",
                                frame.width,
                                frame.height
                            );
                        } else {
                            log::warn!(
                                "[unbound-app] Could not upload video frame for {handle:?} ({}x{}): {error:?}",
                                frame.width,
                                frame.height
                            );
                        }
                        let stale_slot = self
                            .runtime
                            .asset_hub_mut()
                            .mark_video_surface_upload_failed(
                                handle,
                                frame.width,
                                frame.height,
                                frame.format,
                            );
                        if lost {
                            return true;
                        }
                        if let Some(stale_slot) = stale_slot {
                            for blur_slot in self.blur_tracker.remove_all_for_source(stale_slot) {
                                let _ = renderer.destroy_external_texture(blur_slot);
                            }
                            self.runtime
                                .asset_hub_mut()
                                .clear_blurred_texture_slots_for_source(stale_slot);
                            if let Err(destroy_err) = renderer.destroy_video_surface(stale_slot) {
                                eprintln!(
                                    "[unbound-app] Could not destroy failed video surface {handle:?} (slot {stale_slot}): {destroy_err:?}"
                                );
                            }
                        }
                        needs_redraw = true;
                    }
                },
                VideoSurfaceOp::Evict { handle, slot } => {
                    for blur_slot in self.blur_tracker.remove_all_for_source(slot) {
                        let _ = renderer.destroy_external_texture(blur_slot);
                    }
                    self.runtime
                        .asset_hub_mut()
                        .clear_blurred_texture_slots_for_source(slot);
                    if let Err(error) = renderer.destroy_video_surface(slot) {
                        eprintln!(
                            "[unbound-app] Could not destroy evicted video surface {handle:?} (slot {slot}): {error:?}"
                        );
                    }
                    needs_redraw = true;
                }
                VideoSurfaceOp::Release { handle, slot } => {
                    if let Some(slot) = slot {
                        for blur_slot in self.blur_tracker.remove_all_for_source(slot) {
                            let _ = renderer.destroy_external_texture(blur_slot);
                        }
                        self.runtime
                            .asset_hub_mut()
                            .clear_blurred_texture_slots_for_source(slot);
                        if let Err(error) = renderer.destroy_video_surface(slot) {
                            eprintln!(
                                "[unbound-app] Could not destroy released video surface {handle:?} (slot {slot}): {error:?}"
                            );
                        }
                    }
                }
            }
        }
        if needs_redraw {
            self.runtime.invalidate();
            window.request_redraw();
        }
        false
    }

    /// 执行本帧外部纹理与视频表面的零拷贝 GPU 高斯模糊 Pass 并缓存输出槽位。
    pub(crate) fn process_texture_blurs(
        &mut self,
        requests: &[crate::TextureBlurRequest],
        window: &NativeWindow,
    ) -> bool {
        if requests.is_empty() {
            return false;
        }
        let Some(renderer) = self.renderer.as_mut() else {
            return false;
        };
        let slot_changed = crate::process_texture_blurs(
            renderer,
            self.blur_tracker,
            self.runtime.asset_hub_mut(),
            requests,
        );
        if slot_changed {
            self.runtime.backfill_blurred_texture_slots();
            self.runtime.invalidate();
            window.request_redraw();
        }
        slot_changed
    }

    /// 同步本帧活跃的 3D 视口离屏渲染目标、暂停未挂载/零尺寸视口，并回写 Bindless 槽位及派发计数。
    /// 返回 `true` 表示同步过程中捕获到 `DeviceLost`，调用方应短路并触发设备恢复。
    pub(crate) fn sync_custom_viewports(
        &mut self,
        entries: &[crate::CustomViewportFrameEntry],
        window: &NativeWindow,
    ) -> bool {
        let Some(renderer) = self.renderer.as_mut() else {
            return false;
        };
        let (pass_device_lost, mut slot_changed) =
            apply_viewport_pass_ops(self.runtime, renderer, self.viewport_pass_factories);
        if pass_device_lost {
            return true;
        }
        let mut active_ids = HashSet::with_capacity(entries.len());
        let mut awaiting_first_render = false;
        for entry in entries {
            active_ids.insert(entry.viewport_id);
            if let Err(error) = renderer.sync_viewport_layout(
                entry.viewport_id,
                entry.logical_rect,
                entry.render_scale,
                entry.physical_size,
            ) {
                if is_device_lost(&error) {
                    log::error!(
                        "[unbound-app] Could not sync 3D viewport target {:?}: {error:?}",
                        entry.viewport_id
                    );
                    return true;
                }
                log::warn!(
                    "[unbound-app] Could not sync 3D viewport target {:?}: {error:?}",
                    entry.viewport_id
                );
            }
            let committed = renderer.viewport_bindless_slot(entry.viewport_id);
            if self.runtime.viewport_slot(entry.viewport_id) != committed {
                slot_changed = true;
            }
            if committed.is_none() && entry.physical_size.is_some() {
                awaiting_first_render = true;
            }
            self.runtime
                .commit_viewport_slot(entry.viewport_id, committed);
        }
        // 本帧未挂载或退化为零尺寸的已注册视口需显式暂停，避免继续离屏渲染。
        for id in renderer.viewport_ids() {
            if active_ids.contains(&id) {
                continue;
            }
            if let Err(error) =
                renderer.sync_viewport_layout(id, unbound_math::Rect::ZERO, 1.0, None)
            {
                if is_device_lost(&error) {
                    log::error!(
                        "[unbound-app] Could not pause inactive 3D viewport target {id:?}: {error:?}"
                    );
                    return true;
                }
                log::warn!(
                    "[unbound-app] Could not pause inactive 3D viewport target {id:?}: {error:?}"
                );
            }
        }
        let dispatches = renderer.take_viewport_pass_dispatches();
        if dispatches > 0 {
            self.runtime.record_viewport_pass_dispatches(dispatches);
        }
        if slot_changed {
            self.runtime.invalidate();
            window.request_redraw();
        } else if awaiting_first_render {
            window.request_redraw();
        }
        false
    }

    /// 消费本帧 BC7 压缩纹理图集页与独立大图操作（不支持 BC7 时自动降级至 RGBA8 软解码路径）。
    pub(crate) fn process_bc7_ops(
        &mut self,
        ops: Vec<Bc7GpuOp>,
        window: &NativeWindow,
        paint_only_invalidate: bool,
    ) {
        if ops.is_empty() {
            return;
        }
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let supports_bc7 = renderer.compressed_texture_capabilities().supports_bc7;
        let mut needs_redraw = false;
        let mut dirty_fallback_pages: FxHashSet<AtlasPageId> = FxHashSet::default();

        for op in ops {
            match op {
                Bc7GpuOp::CreateAtlasPage { page_id } => {
                    if supports_bc7 {
                        match renderer.create_bc7_atlas_page(page_id.0) {
                            Ok(slot) => {
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_bc7_page_slot(page_id, Ok(slot));
                                needs_redraw = true;
                            }
                            Err(error) => {
                                eprintln!(
                                    "[unbound-app] Could not create BC7 atlas page {page_id:?}: {error:?}"
                                );
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_bc7_page_slot(page_id, Err(format!("{error:?}")));
                                needs_redraw = true;
                            }
                        }
                    } else {
                        let page_bytes =
                            (BC7_ATLAS_PAGE_SIZE as usize) * (BC7_ATLAS_PAGE_SIZE as usize) * 4;
                        let canvas = vec![0u8; page_bytes];
                        let desc = ManagedExternalTextureDesc::new(
                            BC7_ATLAS_PAGE_SIZE,
                            BC7_ATLAS_PAGE_SIZE,
                            false,
                        );
                        match renderer.upload_external_rgba8(desc, &canvas) {
                            Ok(slot) => {
                                self.bc7_fallback_pages.insert(page_id, (slot, canvas));
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_bc7_page_slot(page_id, Ok(slot));
                                needs_redraw = true;
                            }
                            Err(error) => {
                                eprintln!(
                                    "[unbound-app] Could not create RGBA8 fallback atlas page {page_id:?}: {error:?}"
                                );
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_bc7_page_slot(page_id, Err(format!("{error:?}")));
                                needs_redraw = true;
                            }
                        }
                    }
                }
                Bc7GpuOp::UploadAtlasRegion {
                    page_id,
                    x,
                    y,
                    width,
                    height,
                    bytes,
                } => {
                    if supports_bc7 {
                        if let Err(error) = renderer
                            .stage_bc7_atlas_subregion(page_id.0, x, y, width, height, &bytes)
                        {
                            eprintln!(
                                "[unbound-app] Could not stage BC7 atlas region on {page_id:?} ({x}, {y}, {width}x{height}): {error:?}"
                            );
                        } else {
                            needs_redraw = true;
                        }
                    } else if let Some((_, canvas)) = self.bc7_fallback_pages.get_mut(&page_id) {
                        match CompressedTexturePayload::bc7_unorm(width, height, bytes) {
                            Ok(payload) => {
                                let rgba = decode_bc7_to_rgba8_fallback(&payload);
                                let page_stride = (BC7_ATLAS_PAGE_SIZE as usize) * 4;
                                let row_bytes = (width as usize) * 4;
                                for row in 0..(height as usize) {
                                    let dst_offset =
                                        ((y as usize) + row) * page_stride + (x as usize) * 4;
                                    let src_offset = row * row_bytes;
                                    if dst_offset + row_bytes <= canvas.len()
                                        && src_offset + row_bytes <= rgba.len()
                                    {
                                        canvas[dst_offset..dst_offset + row_bytes].copy_from_slice(
                                            &rgba[src_offset..src_offset + row_bytes],
                                        );
                                    }
                                }
                                dirty_fallback_pages.insert(page_id);
                            }
                            Err(error) => {
                                eprintln!(
                                    "[unbound-app] Invalid BC7 payload for RGBA8 fallback page {page_id:?}: {error}"
                                );
                            }
                        }
                    }
                }
                Bc7GpuOp::DestroyAtlasPage { page_id } => {
                    if supports_bc7 {
                        if let Err(error) = renderer.destroy_bc7_atlas_page(page_id.0) {
                            eprintln!(
                                "[unbound-app] Could not destroy BC7 atlas page {page_id:?}: {error:?}"
                            );
                        }
                    } else if let Some((slot, _)) = self.bc7_fallback_pages.remove(&page_id) {
                        dirty_fallback_pages.remove(&page_id);
                        if let Err(error) = renderer.destroy_external_texture(slot) {
                            eprintln!(
                                "[unbound-app] Could not destroy RGBA8 fallback atlas page {page_id:?} (slot {slot}): {error:?}"
                            );
                        }
                    }
                }
                Bc7GpuOp::UploadStandalone {
                    asset_id,
                    width,
                    height,
                    bytes,
                } => {
                    if supports_bc7 {
                        match renderer.upload_external_bc7(width, height, &bytes) {
                            Ok(slot) => {
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_bc7_standalone_slot(asset_id, Ok(slot));
                                needs_redraw = true;
                            }
                            Err(error) => {
                                eprintln!(
                                    "[unbound-app] Could not upload standalone BC7 texture {asset_id:?} ({width}x{height}): {error:?}"
                                );
                                self.runtime.asset_hub_mut().commit_bc7_standalone_slot(
                                    asset_id,
                                    Err(format!("{error:?}")),
                                );
                                needs_redraw = true;
                            }
                        }
                    } else {
                        match CompressedTexturePayload::bc7_unorm(width, height, bytes) {
                            Ok(payload) => {
                                let rgba = decode_bc7_to_rgba8_fallback(&payload);
                                let desc = ManagedExternalTextureDesc::new(width, height, false);
                                match renderer.upload_external_rgba8(desc, &rgba) {
                                    Ok(slot) => {
                                        self.bc7_fallback_standalone.insert(asset_id, slot);
                                        self.runtime
                                            .asset_hub_mut()
                                            .commit_bc7_standalone_slot(asset_id, Ok(slot));
                                        needs_redraw = true;
                                    }
                                    Err(error) => {
                                        eprintln!(
                                            "[unbound-app] Could not upload standalone RGBA8 fallback texture {asset_id:?}: {error:?}"
                                        );
                                        self.runtime.asset_hub_mut().commit_bc7_standalone_slot(
                                            asset_id,
                                            Err(format!("{error:?}")),
                                        );
                                        needs_redraw = true;
                                    }
                                }
                            }
                            Err(error) => {
                                eprintln!(
                                    "[unbound-app] Invalid standalone BC7 payload for {asset_id:?}: {error}"
                                );
                                self.runtime
                                    .asset_hub_mut()
                                    .commit_bc7_standalone_slot(asset_id, Err(error.to_string()));
                                needs_redraw = true;
                            }
                        }
                    }
                }
                Bc7GpuOp::DestroyStandalone { asset_id, slot } => {
                    if supports_bc7 {
                        if let Err(error) = renderer.destroy_external_bc7(slot) {
                            eprintln!(
                                "[unbound-app] Could not destroy standalone BC7 texture {asset_id:?} (slot {slot}): {error:?}"
                            );
                        }
                    } else {
                        let target_slot = self
                            .bc7_fallback_standalone
                            .remove(&asset_id)
                            .unwrap_or(slot);
                        if let Err(error) = renderer.destroy_external_texture(target_slot) {
                            eprintln!(
                                "[unbound-app] Could not destroy standalone RGBA8 fallback texture {asset_id:?} (slot {target_slot}): {error:?}"
                            );
                        }
                    }
                }
            }
        }

        for page_id in dirty_fallback_pages {
            let Some((slot, canvas)) = self.bc7_fallback_pages.get(&page_id) else {
                continue;
            };
            if let Err(error) = renderer.update_external_rgba8(*slot, canvas) {
                eprintln!(
                    "[unbound-app] Could not update RGBA8 fallback atlas page {page_id:?}: {error:?}"
                );
            } else {
                needs_redraw = true;
            }
        }

        if needs_redraw {
            if paint_only_invalidate {
                // 常规 BC7 纹理上传仅更新像素内容，按需标记 PAINT 避免无条件触发整树布局重建与命中表刷新。
                self.runtime.invalidate_paint();
            } else {
                self.runtime.invalidate();
            }
            window.request_redraw();
        }
    }

    /// 消费本帧瓦片图集页创建、单元格上传、页面销毁与主动 Staging 裁剪请求。
    pub(crate) fn process_tile_atlas_ops(&mut self, ops: Vec<TileAtlasOp>, window: &NativeWindow) {
        if self.runtime.asset_hub_mut().take_staging_trim_requested() {
            let empty_pages = self
                .runtime
                .asset_hub_mut()
                .reclaim_all_empty_tile_atlas_pages();
            if let Some(renderer) = self.renderer.as_mut() {
                let _ = renderer.trim_staging();
                if !empty_pages.is_empty() {
                    let _ = renderer.reclaim_empty_tile_atlas_pages(&empty_pages);
                }
            }
        }
        if ops.is_empty() {
            return;
        }
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let mut needs_redraw = false;

        for op in ops {
            match op {
                TileAtlasOp::CreatePage {
                    page_id,
                    layout,
                    srgb,
                    enable_storage,
                } => match renderer.create_tile_atlas_page_with_storage(
                    page_id,
                    layout,
                    srgb,
                    enable_storage,
                ) {
                    Ok(slot) => {
                        let allocation_bytes = renderer.tile_atlas_page_allocation_bytes(page_id);
                        self.runtime
                            .asset_hub_mut()
                            .commit_tile_atlas_page_slot_with_allocation(
                                page_id,
                                Ok(slot),
                                allocation_bytes,
                            );
                        needs_redraw = true;
                    }
                    Err(error) => {
                        eprintln!(
                            "[unbound-app] Could not create tile atlas page {page_id}: {error:?}"
                        );
                        self.runtime
                            .asset_hub_mut()
                            .commit_tile_atlas_page_slot_with_allocation(
                                page_id,
                                Err(format!("{error:?}")),
                                None,
                            );
                        needs_redraw = true;
                    }
                },
                TileAtlasOp::UploadCell {
                    page_id,
                    cell_index,
                    x,
                    y,
                    width,
                    height,
                    rgba,
                } => {
                    if let Err(error) = renderer
                        .stage_tile_atlas_cell(page_id, cell_index, x, y, width, height, rgba)
                    {
                        eprintln!(
                            "[unbound-app] Could not stage tile atlas cell {cell_index} on page {page_id} ({x}, {y}, {width}x{height}): {error:?}"
                        );
                    } else {
                        needs_redraw = true;
                    }
                }
                TileAtlasOp::BlitCellFromExternal {
                    page_id,
                    cell_index,
                    content_width,
                    content_height,
                    source,
                } => {
                    if let Err(error) = renderer
                        .stage_tile_atlas_cell_blit_from_external_with_content_size(
                            page_id,
                            cell_index,
                            content_width,
                            content_height,
                            source,
                        )
                    {
                        eprintln!(
                            "[unbound-app] Could not stage external tile atlas blit for cell {cell_index} on page {page_id} ({content_width}x{content_height}): {error:?}"
                        );
                    } else {
                        needs_redraw = true;
                    }
                }
                TileAtlasOp::EvictExternalHeaps { keys } => {
                    let _ = renderer.evict_external_heaps(&keys);
                }
                TileAtlasOp::DestroyPage { page_id } => {
                    if let Err(error) = renderer.destroy_tile_atlas_page(page_id) {
                        eprintln!(
                            "[unbound-app] Could not destroy tile atlas page {page_id}: {error:?}"
                        );
                    }
                }
            }
        }

        if needs_redraw {
            self.runtime.invalidate();
            window.request_redraw();
        }
    }

    /// 严格按“清空资产回执 -> 按策略等待 GPU -> 销毁交换链与表面 -> 释放渲染器”的顺序回收本窗口 Vulkan 资源。
    pub(crate) fn destroy_window_vulkan(
        &mut self,
        swapchain: &mut Option<Swapchain>,
        surface: &mut Option<Surface>,
        strategy: VulkanWaitStrategy,
    ) {
        self.external_gpu_slots.clear();
        *self.blur_tracker = unbound_gpu::TextureBlurSlotTracker::new();
        self.bc7_fallback_pages.clear();
        self.bc7_fallback_standalone.clear();
        self.runtime
            .asset_hub_mut()
            .invalidate_all_external_textures();
        self.runtime.asset_hub_mut().invalidate_all_video_surfaces();
        self.runtime.invalidate_all_viewport_slots();
        self.runtime.asset_hub_mut().invalidate_all_bc7_pages();
        self.runtime.asset_hub_mut().invalidate_all_tile_atlas();
        self.runtime.asset_hub_mut().set_bc7_gpu_backed(false);
        self.runtime
            .asset_hub_mut()
            .set_tile_atlas_gpu_backed(false);
        self.runtime.asset_hub_mut().set_gpu_device_luid(None);
        let renderer = self.renderer.take();
        let swapchain = swapchain.take();
        let surface = surface.take();
        if let Some(renderer) = renderer {
            match strategy {
                VulkanWaitStrategy::DeviceWaitIdle => {
                    // 必须先等待设备空闲，确保在途帧信号量与交换链图像全部退役后再销毁。
                    renderer.gpu.wait_idle();
                }
                VulkanWaitStrategy::PerWindowFenceAndFreeAtlases => {
                    // 1. 等待本窗口全部在飞帧围栏退役：`wait_for_previous_frame()` 仅等最旧槽位，
                    //    会遗漏刚提交的最新在飞帧；
                    // 2. 等待图形/呈现队列空闲：渲染围栏不覆盖 `vkQueuePresentKHR` 对
                    //    `render_finished` 信号量与 `VkSwapchainKHR` 的队列引用，以及无围栏异步视频上传。
                    renderer.wait_all_in_flight_fences();
                    renderer.gpu.wait_graphics_queue_idle();
                }
            }
            if let Some(mut swapchain) = swapchain {
                // 上方已完成设备或图形队列空闲同步，避免在 `Swapchain::destroy` 中重复等待。
                swapchain.mark_queue_idled();
                swapchain.destroy(&renderer.gpu);
            }
            if let Some(surface) = surface {
                surface.destroy(&renderer.gpu);
            }
            let atlases_to_free = match strategy {
                VulkanWaitStrategy::DeviceWaitIdle => None,
                VulkanWaitStrategy::PerWindowFenceAndFreeAtlases => renderer.atlases().cloned(),
            };
            if let Some(atlases) = atlases_to_free {
                // 每个窗口持有独立的 AtlasSet（包含暂存缓冲区），在销毁渲染器前幂等释放。
                atlases.free();
            }
            renderer.destroy();
        }
    }
}

// ============================================================================
// 第 3 层：3D 视口工厂、外观同步与节流/生命周期状态机
// ============================================================================

/// 在运行期追加 3D 视口自定义渲染通道工厂；若渲染器已就绪则立即注册（首帧渲染完成前保持占位槽位 `None`）。
pub(crate) fn register_viewport_pass_factory<A: Application>(
    runtime: &mut AppRuntime<A>,
    renderer: Option<&mut Renderer>,
    factories: &mut Vec<RegisteredViewportPassFactory>,
    factory: impl Fn() -> Box<dyn unbound_gpu::CustomViewportPass> + Send + Sync + 'static,
) {
    let boxed: crate::window_runner::ViewportPassFactory = Box::new(factory);
    let mut resolved_id = None;
    if let Some(renderer) = renderer {
        let pass = boxed();
        let viewport_id = pass.viewport_id();
        resolved_id = Some(viewport_id);
        factories.retain(|entry| entry.id != Some(viewport_id));
        match renderer.register_viewport_pass(pass) {
            Ok(_slot) => {
                let committed = renderer.viewport_bindless_slot(viewport_id);
                runtime.commit_viewport_slot(viewport_id, committed);
            }
            Err(error) => {
                eprintln!(
                    "[unbound-app] Could not register 3D viewport pass {viewport_id:?}: {error:?}"
                );
            }
        }
    }
    factories.push(RegisteredViewportPassFactory {
        id: resolved_id,
        factory: boxed,
    });
}

/// 排空并应用由 [`AppRuntime::register_viewport_pass_factory`] / [`AppRuntime::unregister_viewport_pass`]
/// 入队的动态自定义 3D 视口 Pass 生命周期操作。返回 `(device_lost, slot_changed)`。
pub(crate) fn apply_viewport_pass_ops<A: Application>(
    runtime: &mut AppRuntime<A>,
    renderer: &mut Renderer,
    factories: &mut Vec<RegisteredViewportPassFactory>,
) -> (bool, bool) {
    let ops = runtime.drain_viewport_pass_ops();
    let mut slot_changed = false;
    for op in ops {
        match op {
            crate::ViewportPassOp::RegisterFactory { id, factory } => {
                let pass = factory();
                let actual_id = pass.viewport_id();
                factories.retain(|entry| entry.id != Some(id) && entry.id != Some(actual_id));
                match renderer.register_viewport_pass(pass) {
                    Ok(_slot) => {
                        let committed = renderer.viewport_bindless_slot(actual_id);
                        if runtime.viewport_slot(actual_id) != committed {
                            slot_changed = true;
                        }
                        runtime.commit_viewport_slot(actual_id, committed);
                        factories.push(RegisteredViewportPassFactory {
                            id: Some(actual_id),
                            factory: Box::new(move || factory()),
                        });
                    }
                    Err(error) => {
                        let lost = is_device_lost(&error);
                        if lost {
                            log::error!(
                                "[unbound-app] Could not register dynamic 3D viewport pass {actual_id:?}: {error:?}"
                            );
                        } else {
                            log::warn!(
                                "[unbound-app] Could not register dynamic 3D viewport pass {actual_id:?}: {error:?}"
                            );
                        }
                        factories.push(RegisteredViewportPassFactory {
                            id: Some(actual_id),
                            factory: Box::new(move || factory()),
                        });
                        if lost {
                            return (true, slot_changed);
                        }
                    }
                }
            }
            crate::ViewportPassOp::Unregister { id } => {
                factories.retain(|entry| entry.id != Some(id));
                if runtime.viewport_slot(id).is_some() {
                    slot_changed = true;
                }
                runtime.commit_viewport_slot(id, None);
                if let Err(error) = renderer.unregister_viewport_pass(id) {
                    if is_device_lost(&error) {
                        log::error!(
                            "[unbound-app] Could not unregister dynamic 3D viewport pass {id:?}: {error:?}"
                        );
                        return (true, slot_changed);
                    }
                    log::warn!(
                        "[unbound-app] Could not unregister dynamic 3D viewport pass {id:?}: {error:?}"
                    );
                }
            }
        }
    }
    (false, slot_changed)
}

/// 将所有已登记的 3D 视口通道工厂重新注册到当前渲染器（首帧离屏渲染完成前不提前暴露槽位）。
pub(crate) fn register_all_viewport_passes<A: Application>(
    runtime: &mut AppRuntime<A>,
    renderer: Option<&mut Renderer>,
    factories: &[RegisteredViewportPassFactory],
) {
    let Some(renderer) = renderer else {
        return;
    };
    for entry in factories {
        let pass = (entry.factory)();
        let viewport_id = pass.viewport_id();
        match renderer.register_viewport_pass(pass) {
            Ok(_slot) => {
                let committed = renderer.viewport_bindless_slot(viewport_id);
                runtime.commit_viewport_slot(viewport_id, committed);
            }
            Err(error) => {
                eprintln!(
                    "[unbound-app] Could not register 3D viewport pass {viewport_id:?}: {error:?}"
                );
            }
        }
    }
}

/// 判定窗口标题栏与任务栏图标是否应采用深色主题变体。
///
/// `ThemeKind::HighContrast` 内置为纯黑高对比度调色板，与 DWM 深色模式及托盘深色判定保持一致。
#[must_use]
pub(crate) const fn is_dark_window_icon_theme(theme: ThemeKind) -> bool {
    matches!(theme, ThemeKind::Dark | ThemeKind::HighContrast)
}

/// 窗口外观同步宿主上下文（收拢外观账本、渲染器、表面合成模式与任务栏图标状态）。
pub(crate) struct WindowAppearanceHost<'a> {
    pub(crate) appearance: &'a mut WindowAppearance,
    pub(crate) renderer: &'a mut Option<Renderer>,
    pub(crate) surface_alpha: &'a mut SurfaceAlpha,
    pub(crate) swapchain_dirty: &'a mut bool,
    pub(crate) app_icon: Option<&'a crate::icon::AppIcon>,
    pub(crate) applied_icon_dark: &'a mut Option<bool>,
}

impl WindowAppearanceHost<'_> {
    /// 执行外观变更 Diff（同步原生窗口材质与渲染器清屏透明度）。
    pub(crate) fn apply_appearance_diff(&mut self, window: &NativeWindow, diff: AppearanceDiff) {
        crate::appearance::apply_appearance_diff_to_window(&diff, window);
        if let (Some(clear_alpha), Some(renderer)) = (diff.clear_alpha, self.renderer.as_mut()) {
            renderer.set_clear_alpha(clear_alpha);
        }
    }

    /// 将外观意图账本与深浅色任务栏图标同步至窗口与渲染器。
    pub(crate) fn sync_appearance<A: Application>(
        &mut self,
        runtime: &AppRuntime<A>,
        theme_driver: &ThemeTransitionDriver,
        window: &NativeWindow,
    ) {
        // 运行期从不透明窗口动态切入 Transparent/Mica/Tabbed/Acrylic 时，
        // 自动升格表面合成模式为 PreMultiplied 并触发一次交换链重建。
        let is_software_rasterizer = self
            .renderer
            .as_ref()
            .is_some_and(|renderer| renderer.gpu.is_software_rasterizer());
        let intent = runtime.backdrop_intent();
        let needs_premultiplied = !is_software_rasterizer
            && (matches!(
                intent,
                AppearanceIntent::Material(Some(material))
                    if material != WindowBackdropMaterial::None
            ) || matches!(intent, AppearanceIntent::AccentTint(_)));
        if needs_premultiplied && *self.surface_alpha != SurfaceAlpha::PreMultiplied {
            *self.surface_alpha = SurfaceAlpha::PreMultiplied;
            *self.swapchain_dirty = true;
            window.request_redraw();
        }
        let caps = AppearanceCaps::new(
            unbound_platform::windows_build(),
            runtime.premultiplied_surface() && !is_software_rasterizer,
            unbound_platform::accent_policy_export_available(),
        );
        // 修订后 ADR 0034：原生后景在 t = 0 即刻同步目标深浅模式，与系统 Mica 渐变同步起跑。
        let theme = theme_driver.effective_backdrop_theme();
        self.appearance.set_host_clear_alpha(runtime.clear_alpha());
        self.appearance
            .set_backdrop_strength(runtime.backdrop_strength());
        self.appearance.set_window_active(runtime.window_active());
        let diff = self.appearance.set_intent(intent, caps, theme);
        self.apply_appearance_diff(window, diff);
        let is_dark = is_dark_window_icon_theme(theme);
        if *self.applied_icon_dark != Some(is_dark) {
            if let Some(app_icon) = self.app_icon {
                let icon = app_icon.to_window_icon_for_theme(is_dark);
                if !icon.is_empty() {
                    let _ = window.set_window_icon(&icon);
                }
            }
            *self.applied_icon_dark = Some(is_dark);
        }
    }
}

/// 护盾极端兜底路径：向交换链提交一帧纯主题色 `ClearColor` 清屏帧覆写旧像素缓冲，再允许解除 Cloak。
pub(crate) fn try_present_solid_clear_color_frame(
    renderer: &mut Renderer,
    swapchain: &mut Swapchain,
    restore_clear_alpha: f32,
) -> bool {
    let (width, height) = swapchain.extent();
    if width == 0 || height == 0 {
        return false;
    }
    if renderer.wait_for_previous_frame().is_err() {
        return false;
    }
    let Ok(unbound_gpu::surface::AcquireOutcome::Ready { image, .. }) =
        swapchain.acquire_outcome(100_000_000)
    else {
        return false;
    };
    let empty_scene = unbound_gpu::SceneUpload {
        camera: unbound_gpu::Camera::ui((width as f32, height as f32), 1.0),
        ..unbound_gpu::SceneUpload::default()
    };
    renderer.set_clear_alpha(1.0);
    let rendered = renderer
        .render_into_swapchain(&empty_scene, &image, width, height)
        .is_ok();
    renderer.set_clear_alpha(restore_clear_alpha);
    if !rendered {
        return false;
    }
    swapchain
        .present_outcome_with_damage(&renderer.gpu, image.index, image.render_finished, None)
        .is_ok()
}

/// 每窗节流与延迟显隐（复显/净帧隐藏/净帧最小化/内容护盾）生命周期状态机借用视图。
pub(crate) struct WindowThrottleLifecycle<'a, A: Application> {
    pub(crate) was_suspended: &'a mut bool,
    pub(crate) frame_dropped: &'a mut bool,
    pub(crate) swapchain_dirty: &'a mut bool,
    pub(crate) residency: &'a mut crate::WindowResidencyState,
    pub(crate) deferred_reveal: &'a mut crate::DeferredRevealState,
    pub(crate) deferred_hide: &'a mut crate::DeferredHideState,
    pub(crate) content_shield: &'a mut crate::WindowContentShieldState,
    pub(crate) runtime: &'a mut AppRuntime<A>,
}

/// 切换内容护盾激活态后的执行结果摘要。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ContentShieldActiveOutcome {
    /// 是否命中了后台/遮挡/挂起态同步 Cloak 路径（供跨窗同步队列透传至原生层）。
    pub(crate) cloaked_inactive_or_obscured: bool,
    /// 本次调用是否实际触动了护盾状态（普通未启用护盾窗口收到 `active = false` 时为 `false`）。
    pub(crate) touched_shield: bool,
}

impl<A: Application> WindowThrottleLifecycle<'_, A> {
    /// 将原生窗口上可能由 `WndProc` 或跨窗实时同步直接置位的 Cloak 与待净帧标记回写到应用层护盾状态机。
    fn sync_native_cloak_flags(&mut self, window: Option<&NativeWindow>) {
        if let Some(window) = window {
            if window.needs_clean_present_before_uncloak() {
                self.content_shield
                    .set_needs_clean_present_before_uncloak(true);
            }
            if window.is_dwm_cloaked() {
                self.content_shield.set_cloaked(true);
            }
        }
    }
    /// 判断当前是否处于高优先级安全重绘通道（护盾净帧冲刷/显现等待或净帧隐藏/最小化等待），
    /// 该通道临时绕过 `pacer.is_suspended()` 门控，防止休眠态滞留导致护盾无法完成净帧提交。
    #[must_use]
    pub(crate) fn has_high_priority_redraw_channel(&self) -> bool {
        self.content_shield.requires_high_priority_redraw()
            || self.deferred_reveal.is_shield_protected()
            || self.deferred_hide.is_pending()
    }

    /// 判断当前帧是否因窗口最小化或遮挡暂停而应跳过构建与交换链提交。
    ///
    /// 返回 `(skip, resumed_from_suspend)`：
    /// - 护盾净帧冲刷/显现等待态或净帧隐藏/最小化等待态通过高优先级安全重绘通道绕过 `pacer.is_suspended()`；
    /// - 从暂停态恢复可见时自动置位 `frame_dropped` 并全量失效运行时。
    pub(crate) fn should_skip_frame_for_throttle(&mut self, pacer: &FramePacer) -> (bool, bool) {
        if pacer.is_suspended() && !self.has_high_priority_redraw_channel() {
            *self.was_suspended = true;
            return (true, false);
        }
        if *self.was_suspended {
            *self.was_suspended = false;
            *self.frame_dropped = true;
            self.runtime.invalidate();
            return (false, true);
        }
        (false, false)
    }

    /// 切换内容护盾激活态（可选同步 Iconic 占位规格），统一单窗与多窗路径并守卫三条硬不变量：
    /// - 当 `active == true` 且窗口处于不可见/最小化/遮挡/挂起态时，立即同步 Cloak、
    ///   置位 `needs_clean_present_before_uncloak`，非最小化路径武装多缓冲强制清零并置位 `swapchain_dirty = true`；
    /// - 当 `active == false` 时：
    ///   1. 若原处于激活或 Iconic 占位态且窗口处于不可见/最小化/遮挡/挂起态，自动补挂 Cloak 与待净帧门控
    ///      （非最小化遮挡路径挂起多缓冲清零，最小化/隐藏路径挂起单帧净帧）并保持 Iconic 占位；
    ///   2. 若窗口当前已处于 Cloak 或待净帧门控期，仅更新 `active = false`，延迟至干净帧呈像并解除 Cloak 后自动关闭 Iconic；
    ///   3. 若前台正常可见、未隐身且无待净帧门控，正常关闭 Iconic 占位并请求重绘；未启用护盾的普通窗口保持零介入。
    ///
    /// 返回是否命中了后台/遮挡/挂起态同步 Cloak 路径（供多窗跨窗同步队列透传至原生层）。
    #[expect(clippy::too_many_arguments)]
    pub(crate) fn apply_content_shield_active(
        &mut self,
        active: bool,
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
        swapchain_image_count: u32,
        minimized: bool,
        occluded: bool,
        pacer_suspended: bool,
        pacer: Option<&mut FramePacer>,
        extra_pacer: Option<&mut FramePacer>,
        window: Option<&NativeWindow>,
    ) -> ContentShieldActiveOutcome {
        let was_active = self.content_shield.is_active();
        let iconic_was_enabled = window.is_some_and(NativeWindow::is_iconic_representation_enabled);
        self.sync_native_cloak_flags(window);

        let _ = self.content_shield.set_active(active);
        if let Some(spec) = iconic_placeholder {
            self.content_shield.set_iconic_spec(spec);
            if let Some(window) = window {
                window.set_iconic_placeholder_spec(spec);
            }
        }

        let is_minimized = minimized || window.is_some_and(NativeWindow::is_minimized);
        let is_hidden = !self.residency.is_visible();
        let inactive_or_obscured =
            is_hidden || is_minimized || occluded || *self.was_suspended || pacer_suspended;

        let mut cloaked_inactive_or_obscured = false;
        let mut touched_shield = false;

        if active {
            touched_shield = true;
            if let Some(window) = window {
                let _ =
                    window.set_iconic_representation(true, Some(self.content_shield.iconic_spec()));
                window.invalidate_iconic_bitmaps();
            }
            if inactive_or_obscured {
                cloaked_inactive_or_obscured = true;
                self.content_shield.set_cloaked(true);
                if let Some(window) = window {
                    window.set_dwm_cloaked(true);
                    window.set_needs_clean_present_before_uncloak(true);
                }
                if !is_minimized {
                    self.content_shield
                        .arm_non_minimized_flush(swapchain_image_count);
                    *self.swapchain_dirty = true;
                } else {
                    self.content_shield.arm_single_clean_present();
                }
            }
        } else if (was_active || iconic_was_enabled) && inactive_or_obscured {
            // 不变量 2：不可见/遮挡/挂起态失活自动补挂 Cloak 与待净帧门控，并保持 Iconic 占位直至干净帧呈像。
            touched_shield = true;
            cloaked_inactive_or_obscured = true;
            self.content_shield.set_cloaked(true);
            if let Some(window) = window {
                window.set_dwm_cloaked(true);
                window.set_needs_clean_present_before_uncloak(true);
                if iconic_was_enabled {
                    window.invalidate_iconic_bitmaps();
                }
            }
            if !is_minimized && !is_hidden {
                self.content_shield
                    .arm_non_minimized_flush(swapchain_image_count);
                *self.swapchain_dirty = true;
            } else {
                self.content_shield.arm_single_clean_present();
            }
        } else if self.content_shield.requires_cloak_before_reveal()
            || window.is_some_and(|w| w.needs_clean_present_before_uncloak() || w.is_dwm_cloaked())
        {
            // 不变量 1：待净帧门控或隐身过渡期内禁止提前关闭 Iconic，延迟至干净帧呈像并解除 Cloak 时自动撤除。
            touched_shield = was_active || iconic_was_enabled;
        } else if was_active || iconic_was_enabled {
            // 不变量 3：前台正常可见、未隐身且无待净帧门控时正常关闭 Iconic 占位并请求重绘。
            touched_shield = true;
            if let Some(window) = window
                && iconic_was_enabled
            {
                let _ = window.set_iconic_representation(false, None);
            }
        }

        if touched_shield {
            let now = Instant::now();
            self.runtime.invalidate();
            if let Some(pacer) = pacer {
                pacer.request_immediate(now);
            }
            if let Some(extra) = extra_pacer {
                extra.request_immediate(now);
            }
            if let Some(window) = window {
                window.request_redraw();
            }
        }
        ContentShieldActiveOutcome {
            cloaked_inactive_or_obscured,
            touched_shield,
        }
    }

    /// 带真实交换链图像数（`Surface::image_count()`）的操作系统会话事件处理入口。
    pub(crate) fn apply_system_session_event_with_buffer_count(
        &mut self,
        pacer: &mut FramePacer,
        event: SystemSessionEvent,
        swapchain_image_count: u32,
        window: Option<&NativeWindow>,
    ) -> bool {
        let now = Instant::now();
        let flags = self.runtime.notify_system_session_event(event);
        let policy = self.content_shield.policy();
        let mut shield_triggered = false;

        match event {
            SystemSessionEvent::SessionLocked => {
                if self.content_shield.is_active() || policy.cloak_on_session_lock {
                    self.content_shield.set_cloaked(true);
                    if let Some(window) = window {
                        window.set_dwm_cloaked(true);
                        window.set_needs_clean_present_before_uncloak(true);
                    }
                    self.content_shield
                        .arm_non_minimized_flush(swapchain_image_count);
                    *self.swapchain_dirty = true;
                    shield_triggered = true;
                }
            }
            SystemSessionEvent::PowerSuspending => {
                if self.content_shield.is_active() || policy.cloak_on_power_suspend {
                    self.content_shield.set_cloaked(true);
                    if let Some(window) = window {
                        window.set_dwm_cloaked(true);
                        window.set_needs_clean_present_before_uncloak(true);
                    }
                    self.content_shield
                        .arm_non_minimized_flush(swapchain_image_count);
                    *self.swapchain_dirty = true;
                    shield_triggered = true;
                }
            }
            SystemSessionEvent::SessionUnlocked | SystemSessionEvent::PowerResumed => {
                // 仅对当前非最小化且可见的窗口武装 `reveal_deadline` 与 `deferred_reveal`；
                // 最小化/隐藏窗口继续保持 `cloaked = true` 与 `needs_clean_present_before_uncloak = true`，
                // 避免在 `0x0` 不可呈现态空转 160ms 后误解除 Cloak。
                self.sync_native_cloak_flags(window);
                let can_reveal_now = self.residency.is_visible()
                    && !pacer.is_minimized()
                    && window.is_none_or(|w| !w.is_minimized());
                if self.content_shield.requires_cloak_before_reveal() && can_reveal_now {
                    if let Some(window) = window {
                        window.set_dwm_cloaked(true);
                        window.set_needs_clean_present_before_uncloak(true);
                    }
                    self.content_shield
                        .arm_cloak_before_reveal(now, swapchain_image_count, true);
                    *self.swapchain_dirty = true;
                    let _ = self.deferred_reveal.request_cloaked_reveal(false, true);
                    self.runtime.invalidate();
                    shield_triggered = true;
                }
            }
            SystemSessionEvent::SessionSwitched => {
                if self.content_shield.is_active() || policy.cloak_on_session_lock {
                    self.content_shield.set_cloaked(true);
                    if let Some(window) = window {
                        window.set_dwm_cloaked(true);
                        window.set_needs_clean_present_before_uncloak(true);
                    }
                    self.content_shield
                        .arm_non_minimized_flush(swapchain_image_count);
                    *self.swapchain_dirty = true;
                    shield_triggered = true;
                }
            }
        }

        if flags != crate::DirtyFlags::NONE || shield_triggered {
            pacer.request_immediate(now);
            true
        } else {
            false
        }
    }

    /// 处理窗口最小化状态切换；恢复可见时强制全量失效并标记交换链重建，
    /// 护盾激活态下保持 Cloak 并挂起 `CloakBeforeReveal`，返回是否应立即请求重绘。
    pub(crate) fn apply_minimized_event(
        &mut self,
        pacer: &mut FramePacer,
        minimized: bool,
        window: Option<&NativeWindow>,
    ) -> bool {
        pacer.set_minimized(minimized);
        let _ = self.runtime.set_window_minimized(minimized);
        if minimized {
            if self.content_shield.is_active() || self.content_shield.policy().cloak_on_minimize {
                self.content_shield.set_cloaked(true);
                self.content_shield.arm_single_clean_present();
                if let Some(window) = window {
                    window.set_dwm_cloaked(true);
                    window.set_needs_clean_present_before_uncloak(true);
                }
            }
            *self.was_suspended = true;
            false
        } else {
            let now = Instant::now();
            *self.was_suspended = false;
            *self.frame_dropped = true;
            *self.swapchain_dirty = true;
            self.runtime.invalidate();
            self.sync_native_cloak_flags(window);
            if self.content_shield.requires_cloak_before_reveal() {
                if let Some(window) = window {
                    window.set_dwm_cloaked(true);
                    window.set_needs_clean_present_before_uncloak(true);
                }
                self.content_shield.arm_cloak_before_reveal(now, 2, false);
                let _ = self.deferred_reveal.request_cloaked_reveal(false, true);
            }
            pacer.request_immediate(now);
            true
        }
    }

    /// 处理窗口可见性切换；普通窗口恢复可见时取消挂起复显并强制全量失效，
    /// `CloakBeforeReveal` 期间收到的 `VisibilityChanged(true)` 回声不得提前取消挂起复显门控。
    pub(crate) fn apply_visibility_changed_event(
        &mut self,
        pacer: &mut FramePacer,
        visible: bool,
        window: Option<&NativeWindow>,
    ) -> bool {
        pacer.set_visible(visible);
        self.residency.set_visible(visible);
        let _ = self.runtime.set_window_visible(visible);
        if visible {
            let now = Instant::now();
            if !self.deferred_reveal.is_cloak_before_reveal() {
                let _ = self.deferred_reveal.cancel();
            }
            let _ = self.deferred_hide.cancel();
            *self.was_suspended = false;
            *self.frame_dropped = true;
            *self.swapchain_dirty = true;
            self.runtime.invalidate();
            self.sync_native_cloak_flags(window);
            let can_reveal_now = self.residency.is_visible()
                && !pacer.is_minimized()
                && window.is_none_or(|w| !w.is_minimized());
            if can_reveal_now
                && self.content_shield.requires_cloak_before_reveal()
                && !self.deferred_reveal.is_pending()
            {
                if let Some(window) = window {
                    window.set_dwm_cloaked(true);
                    window.set_needs_clean_present_before_uncloak(true);
                }
                let non_min = self.content_shield.needs_swapchain_recreate();
                self.content_shield.arm_cloak_before_reveal(now, 3, non_min);
                let _ = self.deferred_reveal.request_cloaked_reveal(false, true);
            }
            pacer.request_immediate(now);
            true
        } else {
            let _ = self.deferred_hide.cancel();
            self.content_shield.cancel_pending_reveal();
            *self.was_suspended = true;
            false
        }
    }

    /// 处理窗口遮挡状态切换；解除遮挡时强制全量失效并在非最小化护盾待冲刷时重建交换链并保持 Cloak 门控。
    pub(crate) fn apply_occluded_event(
        &mut self,
        pacer: &mut FramePacer,
        occluded: bool,
        window: Option<&NativeWindow>,
    ) -> bool {
        pacer.set_occluded(occluded);
        let _ = self.runtime.set_window_occluded(occluded);
        if occluded {
            *self.was_suspended = true;
            false
        } else {
            let now = Instant::now();
            *self.was_suspended = false;
            *self.frame_dropped = true;
            self.sync_native_cloak_flags(window);
            if self.content_shield.needs_swapchain_recreate() {
                *self.swapchain_dirty = true;
            }
            if self.content_shield.requires_cloak_before_reveal()
                && !self.deferred_reveal.is_pending()
            {
                if let Some(window) = window {
                    window.set_dwm_cloaked(true);
                    window.set_needs_clean_present_before_uncloak(true);
                }
                let non_min = self.content_shield.needs_swapchain_recreate();
                self.content_shield.arm_cloak_before_reveal(now, 3, non_min);
                let _ = self.deferred_reveal.request_cloaked_reveal(false, true);
            }
            self.runtime.invalidate();
            pacer.request_immediate(now);
            true
        }
    }

    /// 挂起延迟复显：
    /// - 普通未启用护盾窗口维持原有延迟复显行为（零 Cloak、零额外开销）；
    /// - 护盾激活或 `needs_clean_present_before_uncloak` 为真时进入 `CloakBeforeReveal`：
    ///   先同步置位 `DWMWA_CLOAK = TRUE`，保持 `WS_VISIBLE` 与有效客户区尺寸，待干净帧呈像后解除 Cloak。
    pub(crate) fn arm_deferred_reveal(
        &mut self,
        currently_visible: bool,
        activate_foreground: bool,
        pacer: &mut FramePacer,
        extra_pacer: Option<&mut FramePacer>,
        window: &NativeWindow,
        swapchain_image_count: u32,
    ) -> bool {
        self.sync_native_cloak_flags(Some(window));

        let now = Instant::now();
        let use_cloak_before_reveal = self.content_shield.requires_cloak_before_reveal();
        if use_cloak_before_reveal {
            let non_minimized_recovery =
                currently_visible || self.content_shield.needs_swapchain_recreate();
            window.set_dwm_cloaked(true);
            window.set_needs_clean_present_before_uncloak(true);
            self.content_shield.arm_cloak_before_reveal(
                now,
                swapchain_image_count,
                non_minimized_recovery,
            );
            if self.content_shield.needs_swapchain_recreate() {
                *self.swapchain_dirty = true;
            }
            let _ = self
                .deferred_reveal
                .request_cloaked_reveal(activate_foreground, true);
            if !currently_visible {
                // 在 `DWMWA_CLOAK = TRUE` 隐身掩护下先保持 `WS_VISIBLE` 与有效客户区尺寸，
                // 确保可接收 `WM_PAINT` 并完成干净帧 `present` 后再解除 Cloak。
                window.set_visible_no_activate(true);
            }
        } else if !self
            .deferred_reveal
            .request_show(currently_visible, activate_foreground)
        {
            return false;
        }

        pacer.set_visible(true);
        pacer.set_occluded(false);
        pacer.set_minimized(false);
        *self.was_suspended = false;
        *self.frame_dropped = true;
        self.runtime.invalidate();
        pacer.request_immediate(now);
        if let Some(extra) = extra_pacer {
            extra.set_visible(true);
            extra.set_occluded(false);
            extra.set_minimized(false);
            extra.request_immediate(now);
        }
        window.request_redraw();
        true
    }

    /// 在新帧成功 `present` 或进入兜底路径时推进/消费挂起复显状态。
    ///
    /// - 护盾激活态下，未满足多缓冲清零（`SwapchainFlushOnShield`）时继续保持 Cloak 并立即请求下一帧；
    /// - 护盾激活态严禁普通 `fallback_reveal` 放行脏帧；仅在超时或不可恢复渲染失败时先提交 1 帧纯主题色
    ///   `ClearColor` 清屏帧再解除 Cloak。
    #[expect(clippy::too_many_arguments)]
    pub(crate) fn finish_deferred_reveal(
        &mut self,
        state: &mut PlatformState,
        local_pacer: Option<&mut FramePacer>,
        window: &NativeWindow,
        fallback: bool,
        no_activate: bool,
        swapchain_recreated_this_frame: bool,
        unrecoverable_error: bool,
        mut clear_color_fallback: impl FnMut() -> bool,
    ) -> Option<crate::DeferredRevealAction> {
        let now = Instant::now();
        let was_cloak_mode = self.deferred_reveal.is_cloak_before_reveal()
            || self.content_shield.requires_cloak_before_reveal()
            || window.is_dwm_cloaked()
            || window.needs_clean_present_before_uncloak();

        let action = if fallback {
            if was_cloak_mode
                && (window.is_minimized() || {
                    let size = window.inner_size();
                    size.width == 0 || size.height == 0
                })
            {
                // 最小化或 0x0 不可呈现态严禁因超时解除 Cloak 或清除净帧门控标记。
                return None;
            }
            match self
                .content_shield
                .evaluate_fallback(now, unrecoverable_error)
            {
                crate::ShieldRevealFallbackOutcome::ImmediateReveal => {
                    self.deferred_reveal.fallback_reveal()?
                }
                crate::ShieldRevealFallbackOutcome::WaitForCleanPresent => {
                    // 严禁放行未重绘脏帧：保持 Cloak 并持续驱动高优先级重绘。
                    state.pacer.request_immediate(now);
                    if let Some(pacer) = local_pacer {
                        pacer.request_immediate(now);
                    }
                    window.request_redraw();
                    return None;
                }
                crate::ShieldRevealFallbackOutcome::SubmitClearColorThenUncloak => {
                    if !clear_color_fallback() && !unrecoverable_error {
                        // 清屏帧未实际提交（如表面暂不可呈现）：保持 Cloak 并等待下次重建后重绘。
                        *self.swapchain_dirty = true;
                        state.pacer.request_immediate(now);
                        if let Some(pacer) = local_pacer {
                            pacer.request_immediate(now);
                        }
                        window.request_redraw();
                        return None;
                    }
                    self.content_shield.on_clear_color_fallback_presented();
                    window.set_needs_clean_present_before_uncloak(false);
                    self.deferred_reveal.finish_after_clear_color_fallback()?
                }
            }
        } else if was_cloak_mode {
            if !self
                .content_shield
                .on_clean_frame_presented(swapchain_recreated_this_frame)
            {
                // 非最小化多缓冲冲刷尚未满 `Surface::image_count()` 帧：保持 Cloak 并立即续绘下一帧。
                state.pacer.request_immediate(now);
                if let Some(pacer) = local_pacer {
                    pacer.request_immediate(now);
                }
                window.request_redraw();
                return None;
            }
            window.set_needs_clean_present_before_uncloak(false);
            self.deferred_reveal.on_frame_presented()?
        } else {
            self.deferred_reveal.on_frame_presented()?
        };

        if no_activate {
            window.set_visible_no_activate(true);
            if was_cloak_mode {
                window.set_dwm_cloaked(false);
                if !self.content_shield.is_active() && window.is_iconic_representation_enabled() {
                    let _ = window.set_iconic_representation(false, None);
                }
            }
        } else {
            window.set_visible(true);
            if was_cloak_mode {
                window.set_dwm_cloaked(false);
                if !self.content_shield.is_active() && window.is_iconic_representation_enabled() {
                    let _ = window.set_iconic_representation(false, None);
                }
            }
            if action.activate_foreground {
                window.activate_foreground();
            }
        }
        self.residency.set_visible(true);
        if let Some(pacer) = local_pacer {
            pacer.set_visible(true);
            pacer.set_occluded(false);
            pacer.set_minimized(false);
        }
        state.visible = true;
        state.occluded = false;
        state.minimized = false;
        state.pacer.set_visible(true);
        state.pacer.set_occluded(false);
        state.pacer.set_minimized(false);
        state.occlusion.set_visible(true);
        Some(action)
    }

    /// 若窗口当前可见或已在等待净帧隐藏，则取消挂起复显、挂起净帧隐藏并驱动 1 帧干净画面重绘。
    pub(crate) fn arm_deferred_hide(
        &mut self,
        currently_visible: bool,
        now: Instant,
        pacer: &mut FramePacer,
        extra_pacer: Option<&mut FramePacer>,
        window: Option<&NativeWindow>,
    ) -> bool {
        let _ = self.deferred_reveal.cancel();
        if !self.deferred_hide.request_hide(currently_visible, now) {
            return false;
        }
        self.wake_for_deferred_exit(now, pacer, extra_pacer, window);
        true
    }

    /// 若窗口当前可见或已在等待净帧最小化，则取消挂起复显、挂起净帧最小化并驱动 1 帧干净画面重绘。
    pub(crate) fn arm_deferred_minimize(
        &mut self,
        currently_visible: bool,
        now: Instant,
        pacer: &mut FramePacer,
        extra_pacer: Option<&mut FramePacer>,
        window: Option<&NativeWindow>,
    ) -> bool {
        let _ = self.deferred_reveal.cancel();
        if !self.deferred_hide.request_minimize(currently_visible, now) {
            return false;
        }
        self.wake_for_deferred_exit(now, pacer, extra_pacer, window);
        true
    }

    fn wake_for_deferred_exit(
        &mut self,
        now: Instant,
        pacer: &mut FramePacer,
        extra_pacer: Option<&mut FramePacer>,
        window: Option<&NativeWindow>,
    ) {
        pacer.set_visible(true);
        pacer.set_occluded(false);
        pacer.set_minimized(false);
        *self.was_suspended = false;
        *self.frame_dropped = true;
        self.runtime.invalidate();
        pacer.request_immediate(now);
        if let Some(extra) = extra_pacer {
            extra.set_visible(true);
            extra.set_occluded(false);
            extra.set_minimized(false);
            extra.request_immediate(now);
        }
        if let Some(window) = window {
            window.request_redraw();
        }
    }

    /// 零延迟同步 Cloak 瞬隐（`HideAfterImmediateCloak`）：先同步 Cloak 并置位净帧恢复门控，再隐藏窗口并休眠。
    pub(crate) fn apply_immediate_cloak_hide(
        &mut self,
        state: Option<&mut PlatformState>,
        local_pacer: Option<&mut FramePacer>,
        window: Option<&NativeWindow>,
    ) {
        let _ = self.deferred_reveal.cancel();
        let _ = self.deferred_hide.cancel();
        self.content_shield.on_immediate_cloak_hide();
        if let Some(window) = window {
            window.set_dwm_cloaked(true);
            window.set_needs_clean_present_before_uncloak(true);
            if self.content_shield.is_active()
                || self
                    .content_shield
                    .policy()
                    .enable_iconic_placeholder_on_trigger
            {
                let _ =
                    window.set_iconic_representation(true, Some(self.content_shield.iconic_spec()));
                window.invalidate_iconic_bitmaps();
            }
            window.set_visible(false);
        }
        self.residency.set_visible(false);
        *self.was_suspended = true;
        if let Some(pacer) = local_pacer {
            pacer.set_visible(false);
            pacer.set_animating(false);
        }
        if let Some(state) = state {
            state.visible = false;
            state.pacer.set_visible(false);
            state.pacer.set_animating(false);
            state.occlusion.set_visible(false);
        }
    }

    /// 在净帧隐藏状态被消费后，同步执行真实隐藏与节流/驻留态休眠。
    #[cfg(test)]
    pub(crate) fn apply_deferred_hide_completion(
        &mut self,
        state: Option<&mut PlatformState>,
        local_pacer: Option<&mut FramePacer>,
        window: Option<&NativeWindow>,
    ) {
        self.apply_deferred_exit_completion(
            crate::DeferredHideTarget::Hide,
            state,
            local_pacer,
            window,
        );
    }

    /// 按目标退场类型（`Hide` / `Minimize`）同步执行原生隐藏或最小化与节流休眠。
    pub(crate) fn apply_deferred_exit_completion(
        &mut self,
        target: crate::DeferredHideTarget,
        state: Option<&mut PlatformState>,
        local_pacer: Option<&mut FramePacer>,
        window: Option<&NativeWindow>,
    ) {
        match target {
            crate::DeferredHideTarget::Hide => {
                if let Some(window) = window {
                    if self.content_shield.is_active() {
                        window.set_dwm_cloaked(true);
                        window.set_needs_clean_present_before_uncloak(true);
                        self.content_shield.on_immediate_cloak_hide();
                    }
                    window.set_visible(false);
                }
                self.residency.set_visible(false);
                *self.was_suspended = true;
                if let Some(pacer) = local_pacer {
                    pacer.set_visible(false);
                    pacer.set_animating(false);
                }
                if let Some(state) = state {
                    state.visible = false;
                    state.pacer.set_visible(false);
                    state.pacer.set_animating(false);
                    state.occlusion.set_visible(false);
                }
            }
            crate::DeferredHideTarget::Minimize => {
                let shield_cloak = self.content_shield.is_active()
                    || self.content_shield.policy().cloak_on_minimize;
                if shield_cloak {
                    self.content_shield.set_cloaked(true);
                    self.content_shield.arm_single_clean_present();
                }
                if let Some(window) = window {
                    if shield_cloak {
                        window.set_dwm_cloaked(true);
                        window.set_needs_clean_present_before_uncloak(true);
                        if self
                            .content_shield
                            .policy()
                            .enable_iconic_placeholder_on_trigger
                            || self.content_shield.is_active()
                        {
                            let _ = window.set_iconic_representation(
                                true,
                                Some(self.content_shield.iconic_spec()),
                            );
                            window.invalidate_iconic_bitmaps();
                        }
                    }
                    window.set_minimized(true);
                }
                *self.was_suspended = true;
                if let Some(pacer) = local_pacer {
                    pacer.set_minimized(true);
                    pacer.set_animating(false);
                }
                if let Some(state) = state {
                    state.minimized = true;
                    state.pacer.set_minimized(true);
                    state.pacer.set_animating(false);
                }
            }
        }
    }

    /// 在干净帧成功 `present` 或进入兜底路径时消费挂起净帧隐藏/最小化状态，返回消费的目标动作。
    pub(crate) fn finish_deferred_hide(
        &mut self,
        state: &mut PlatformState,
        local_pacer: Option<&mut FramePacer>,
        window: &NativeWindow,
        fallback: bool,
    ) -> Option<crate::DeferredHideTarget> {
        let target = if fallback {
            self.deferred_hide.fallback_target()
        } else {
            self.deferred_hide.on_frame_presented_target()
        }?;
        self.apply_deferred_exit_completion(target, Some(state), local_pacer, Some(window));
        Some(target)
    }

    /// 轮询净帧隐藏/最小化极短兜底超时；若已超时则消费挂起态并立即完成目标动作，返回消费的目标动作。
    pub(crate) fn poll_deferred_hide_timeout(
        &mut self,
        now: Instant,
        state: &mut PlatformState,
        local_pacer: Option<&mut FramePacer>,
        window: &NativeWindow,
    ) -> Option<crate::DeferredHideTarget> {
        let target = self.deferred_hide.poll_timeout_target(now)?;
        self.apply_deferred_exit_completion(target, Some(state), local_pacer, Some(window));
        Some(target)
    }
}

// ============================================================================
// 第 4 层：统一窗口命令分发与 `RequestClose` 重入护栏
// ============================================================================

/// 单条非 `RequestClose` 窗口命令被宿主分发器消费后的控制流结果。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommandStepOutcome {
    /// 是否立即退出当前窗口/应用并中止本批次剩余命令。
    pub(crate) exit: bool,
    /// 本条命令是否已处理关闭或隐藏语义（供非 `Custom` 策略兜底关闭判定）。
    pub(crate) handled_close_or_hide: bool,
    /// 本条命令显式声明的窗口可见性变更。
    pub(crate) explicit_visible: Option<bool>,
    /// 是否中止继续排空本批次剩余命令（但不一定立刻置 `should_exit = true`）。
    pub(crate) stop_draining: bool,
}

impl CommandStepOutcome {
    /// 普通命令的默认控制流结果（不退出、未处理关闭/隐藏、不中断排空）。
    pub(crate) const NONE: Self = Self {
        exit: false,
        handled_close_or_hide: false,
        explicit_visible: None,
        stop_draining: false,
    };

    /// 构造立即退出当前窗口或应用的结果。
    pub(crate) const fn exit() -> Self {
        Self {
            exit: true,
            handled_close_or_hide: true,
            explicit_visible: None,
            stop_draining: true,
        }
    }

    /// 构造已处理关闭或隐藏语义、但继续排空后续命令的结果。
    pub(crate) const fn handled_close_or_hide(explicit_visible: Option<bool>) -> Self {
        Self {
            exit: false,
            handled_close_or_hide: true,
            explicit_visible,
            stop_draining: false,
        }
    }
}

/// 统一命令分发器的 `RequestClose` 裁决时机。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RequestCloseDispatchMode {
    /// 在命令循环内就地执行 `RequestClose` 裁决与嵌套排空。
    Immediate,
    /// 在命令循环内仅按 `allow_request_close` 护栏登记一次，待批次同步后再执行裁决。
    Deferred,
}

/// 统一命令分发批次的汇总结果。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommandDispatchOutcome {
    /// 是否要求宿主退出当前窗口或应用进程。
    pub(crate) should_exit: bool,
    /// 本批次（含嵌套排空）最后一次显式声明的可见性变更。
    pub(crate) explicit_visible: Option<bool>,
    /// 本批次（含嵌套排空）是否已处理关闭或隐藏语义。
    pub(crate) handled_close_or_hide: bool,
    /// 是否在 `Deferred` 模式下记录到了待裁决的 `RequestClose`。
    pub(crate) deferred_request_close: bool,
}

/// `RequestClose` 命中策略裁决后的宿主回调结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RequestCloseActionResult {
    /// 宿主已完成隐藏到托盘（`HideToTray`）。
    HiddenToTray { explicit_visible: Option<bool> },
    /// 策略直接裁决关闭/退出；若 `exit_now` 为 `true`，分发器立即置 `should_exit = true` 并短路。
    Exit { exit_now: bool },
    /// 已向应用派发 `CloseRequested` 并完成必要的活动记录，待分发器执行嵌套排空与兜底。
    Dispatched {
        policy: crate::WindowClosePolicy,
        stopped: bool,
    },
    /// 目标窗口已不存在，跳过本条关闭请求。
    Skipped,
}

/// 供单窗 live/headless、多窗 headless/live 与控制面共用的窗口命令分发宿主接口。
pub(crate) trait WindowCommandHost {
    /// 排空当前宿主的一批待处理 [`crate::WindowCommand`]。
    fn drain_commands(&mut self) -> Vec<crate::WindowCommand>;

    /// 返回当前宿主处理 `WindowCommand::RequestClose` 的时机模式。
    fn request_close_mode(&self) -> RequestCloseDispatchMode {
        RequestCloseDispatchMode::Immediate
    }

    /// 在 `Immediate` 或 `Deferred` 模式下，是否因目标窗口已入队关闭而跳过后续重复 `RequestClose`。
    fn is_self_closing(&self) -> bool {
        false
    }

    /// 分发单条非 `RequestClose` 命令。
    fn dispatch_command(&mut self, cmd: crate::WindowCommand) -> CommandStepOutcome;

    /// 执行一次 `RequestClose` 的策略裁决与前置动作（隐藏到托盘 / 直接退出 / 派发给应用）。
    fn begin_request_close(&mut self) -> RequestCloseActionResult;

    /// 执行 `DispatchToApp` 后的嵌套命令排空。
    ///
    /// 默认以 `allow_request_close = false` 递归调用 [`dispatch_window_commands`]；
    /// 宿主若在单批次循环外存在延后同步阶段（如多窗 live），可覆写本方法在嵌套调用中复用同一收尾路径，
    /// 并同样强制传入 `allow_request_close = false` 保持防重入语义。
    fn drain_nested_commands(&mut self) -> CommandDispatchOutcome
    where
        Self: Sized,
    {
        dispatch_window_commands(self, false)
    }

    /// 在嵌套排空结束后，判断是否应直接中止外层剩余命令循环（如多窗 `pending_app_exit`）。
    fn should_abort_after_nested(&self) -> bool {
        false
    }

    /// 判断是否应在应用未消费 `CloseRequested` 且未自行关闭/隐藏时触发默认关闭兜底。
    fn should_fallback_close(
        &self,
        policy: crate::WindowClosePolicy,
        stopped: bool,
        nested_handled_close_or_hide: bool,
    ) -> bool {
        policy != crate::WindowClosePolicy::Custom && !stopped && !nested_handled_close_or_hide
    }

    /// 执行非 `Custom` 策略下的默认关闭/退出兜底；返回 `true` 表示立即置 `should_exit = true` 并短路。
    fn apply_fallback_close(&mut self) -> bool;
}

/// 执行单次 `RequestClose` 的策略裁决、嵌套防重入排空与默认关闭兜底。
///
/// 在 `Deferred` 模式下（如多窗 live），宿主可在完成本批次显隐与浮层同步后直接调用本函数，
/// 从而复用与 `Immediate` 模式完全一致的关闭语义与重入护栏。
pub(crate) fn run_request_close<H: WindowCommandHost>(
    host: &mut H,
    outcome: &mut CommandDispatchOutcome,
) -> bool {
    match host.begin_request_close() {
        RequestCloseActionResult::Skipped => false,
        RequestCloseActionResult::HiddenToTray { explicit_visible } => {
            outcome.handled_close_or_hide = true;
            if explicit_visible.is_some() {
                outcome.explicit_visible = explicit_visible;
            }
            false
        }
        RequestCloseActionResult::Exit { exit_now } => {
            outcome.handled_close_or_hide = true;
            if exit_now {
                outcome.should_exit = true;
                true
            } else {
                false
            }
        }
        RequestCloseActionResult::Dispatched { policy, stopped } => {
            let nested = host.drain_nested_commands();
            if nested.explicit_visible.is_some() {
                outcome.explicit_visible = nested.explicit_visible;
            }
            if nested.handled_close_or_hide {
                outcome.handled_close_or_hide = true;
            }
            if nested.should_exit {
                outcome.should_exit = true;
                return true;
            }
            if host.should_abort_after_nested() {
                return true;
            }
            if host.should_fallback_close(policy, stopped, nested.handled_close_or_hide) {
                outcome.handled_close_or_hide = true;
                if host.apply_fallback_close() {
                    outcome.should_exit = true;
                    return true;
                }
            }
            false
        }
    }
}

/// 统一排空并分发一批 [`crate::WindowCommand`]，内置 `allow_request_close` 同帧防重入护栏。
///
/// 覆盖单窗 live/headless、多窗 headless/live 及无头控制面全部 5 处宿主入口：
/// 同帧内最多处理一次 `WindowCommand::RequestClose`，并在 `DispatchToApp` 嵌套排空时
/// 强制以 `allow_request_close = false` 递归进入，杜绝回调重入导致的双倍关闭或无限递归。
pub(crate) fn dispatch_window_commands<H: WindowCommandHost>(
    host: &mut H,
    allow_request_close: bool,
) -> CommandDispatchOutcome {
    let mut outcome = CommandDispatchOutcome::default();
    let mut handled_request_close = false;
    let mode = host.request_close_mode();
    let cmds = host.drain_commands();
    for cmd in cmds {
        if matches!(cmd, crate::WindowCommand::RequestClose) {
            // 防循环重入护栏：同帧内仅处理首次 `RequestClose`，忽略回调中嵌套推入的重入请求。
            if !allow_request_close || handled_request_close || host.is_self_closing() {
                continue;
            }
            handled_request_close = true;
            match mode {
                RequestCloseDispatchMode::Immediate => {
                    if run_request_close(host, &mut outcome) {
                        return outcome;
                    }
                }
                RequestCloseDispatchMode::Deferred => {
                    outcome.deferred_request_close = true;
                }
            }
            continue;
        }
        let step = host.dispatch_command(cmd);
        if step.explicit_visible.is_some() {
            outcome.explicit_visible = step.explicit_visible;
        }
        if step.handled_close_or_hide {
            outcome.handled_close_or_hide = true;
        }
        if step.exit {
            outcome.should_exit = true;
            return outcome;
        }
        if step.stop_draining {
            return outcome;
        }
    }
    outcome
}

// ============================================================================
// 第 4 层：统一宿主调度骨架（WindowHostDriver）
// ============================================================================

/// 计算原生窗口的 DPI 缩放因子与逻辑像素尺寸（供无障碍出口物理坐标换算与根节点回填）。
#[must_use]
pub(crate) fn window_a11y_metrics(window: &NativeWindow) -> (f32, (f32, f32)) {
    let raw_scale = window.scale_factor() as f32;
    let scale = if raw_scale.is_finite() && raw_scale > 0.0 {
        raw_scale
    } else {
        1.0
    };
    let phys = window.inner_size();
    (
        scale,
        (phys.width as f32 / scale, phys.height as f32 / scale),
    )
}

/// 单窗口运行器（[`crate::window_runner::WindowedRunner`]）与多窗口协调器
/// （[`crate::multi_window::MultiWindowCoordinator`]）共享的统一宿主调度接口。
///
/// 外部 [`unbound_platform::PlatformApp`] 接缝保持不变；两套宿主仅作为薄内部适配器实现本 trait，
/// 分别提供固定单槽位解析 vs 多窗共享 `VkDevice` 路由表与 GPU 恢复熔断策略，
/// 而无障碍路由、唤醒聚合、辅助窗口创建优先级、队列消费与事件/帧前置调度统一收拢于 `drive_*` 函数。
pub(crate) trait WindowHostDriver {
    /// 宿主驱动的应用类型。
    type App: Application;

    /// 判断原生窗口是否为轻量弹出窗（无障碍建树与帧调度统一跳过）。
    fn is_popup_window(&self, window: &NativeWindow) -> bool;

    /// 判断窗口 ID 是否属于预热中的托盘自定义菜单窗口。
    fn is_prewarmed_tray_window(&self, window_id: WindowId) -> bool;

    /// 若 `window_id` 是独立 DevTools 窗口，返回其宿主运行时与宿主窗口标题。
    fn resolve_devtools_host_runtime_mut(
        &mut self,
        window_id: WindowId,
    ) -> Option<(&mut AppRuntime<Self::App>, &str)>;

    /// 解析普通应用窗口对应的运行时与窗口标题。
    fn resolve_host_runtime_mut(
        &mut self,
        window_id: WindowId,
    ) -> Option<(&mut AppRuntime<Self::App>, &str)>;

    /// 在挂载平台唤醒闭包前执行的宿主专属动作（如启动控制网关或缓存 waker）。
    fn on_attach_waker(&mut self, waker: &Arc<dyn Fn() + Send + Sync>);

    /// 遍历当前宿主管理的全部运行时实例（单窗 1 个，多窗遍历注册表槽位）。
    fn for_each_runtime_mut(&mut self, f: impl FnMut(&mut AppRuntime<Self::App>));

    /// 判断任一受管窗口是否存在高优先级唤醒需求（延迟复显、延迟隐藏或 ADR-0146 内容护盾重绘）。
    fn has_urgent_wake(&self) -> bool;

    /// 计算运行期离散定时器的最早唤醒时间点。
    fn next_runtime_wake_at(&self, now: Instant) -> Option<Instant>;

    /// 返回宿主附加的后台唤醒时间点（如多窗空闲资源回收节拍）。
    fn extra_next_wake(&self, _now: Instant) -> Option<Instant> {
        None
    }

    /// 消费待同步的轻量弹出窗配置请求。
    fn take_pending_popup_syncs_slot(&mut self) -> Vec<(u64, PopupWindowConfig)>;

    /// 消费待关闭的轻量弹出窗请求。
    fn take_pending_popup_closes_slot(&mut self) -> Vec<u64>;

    /// 消费应用显式申请的新窗口请求（默认无；多窗适配器覆写）。
    fn take_pending_app_window_request(&mut self) -> Option<WindowConfig> {
        None
    }

    /// 当前宿主是否已具备可挂载辅助窗口（独立 DevTools / 托盘菜单）的 GPU 表面或共享设备。
    fn has_gpu_surface_for_aux_windows(&self) -> bool;

    /// 若存在待创建的独立 DevTools 窗口，返回其创建配置并更新宿主挂起状态。
    fn take_pending_devtools_window_request(&mut self) -> Option<WindowConfig>;

    /// 若满足预热条件，返回托盘自定义菜单窗口创建配置并标记预热已发起。
    fn take_pending_tray_prewarm_request(&mut self) -> Option<WindowConfig>;

    /// 消费待关闭窗口 ID 列表。
    fn take_pending_window_closes_slot(&mut self) -> Vec<WindowId>;

    /// 消费待同步的浮动窗口 live 状态更新。
    fn take_pending_floating_syncs_slot(&mut self) -> Vec<(WindowId, FloatingLiveSync)>;

    /// 消费待同步的窗口内容护盾 live 状态更新（默认无；多窗适配器覆写）。
    fn take_pending_shield_syncs_slot(&mut self) -> Vec<(WindowId, PendingShieldLiveSync)> {
        Vec::new()
    }

    /// 消费待前置激活的窗口 ID 列表（默认无；多窗适配器覆写）。
    fn take_pending_window_activations_slot(&mut self) -> Vec<WindowId> {
        Vec::new()
    }

    /// 每次事件或帧调度入口统一执行的前置钩子（如多窗空闲资源回收节拍）。
    fn before_event_or_frame(&mut self, _now: Instant) {}

    /// 执行宿主专属的事件路由与状态推进。
    fn handle_host_event(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        event: PlatformEvent,
    ) -> Flow;

    /// 执行宿主专属的帧渲染、呈现与恢复熔断推进。
    fn handle_host_frame(&mut self, state: &mut PlatformState, window: &NativeWindow) -> Flow;
}

/// 统一生成指定原生窗口的 AccessKit 语义树更新。
///
/// 自动跳过轻量原生弹出窗与预热托盘菜单窗（避免重复建树）；
/// 独立 DevTools 窗口与普通应用窗口分别路由至对应的运行时入口。
pub(crate) fn drive_accessibility_update_for_window<D: WindowHostDriver>(
    driver: &mut D,
    window: &NativeWindow,
) -> Option<accesskit::TreeUpdate> {
    // 轻量原生弹出窗的语义已由宿主树 `overlay.a11y` 统一表达，避免重复建树。
    if driver.is_popup_window(window) {
        return None;
    }
    let window_id = WindowId(window.id().0 as u64);
    if driver.is_prewarmed_tray_window(window_id) {
        return None;
    }
    let (scale, logical_size) = window_a11y_metrics(window);
    if let Some((host_runtime, host_title)) = driver.resolve_devtools_host_runtime_mut(window_id) {
        let dt_title = crate::devtools_window::devtools_window_config(host_title).title;
        return host_runtime.take_devtools_accessibility_update(scale, &dt_title, logical_size);
    }
    let (runtime, title) = driver.resolve_host_runtime_mut(window_id)?;
    runtime.take_accessibility_update_for_window(scale, title, logical_size)
}

/// 统一分发指定原生窗口的 AccessKit 动作请求并按脏标记驱动重绘节拍。
pub(crate) fn drive_accessibility_action<D: WindowHostDriver>(
    driver: &mut D,
    state: &mut PlatformState,
    window: &NativeWindow,
    request: unbound_platform::A11yRequest,
) -> Flow {
    if driver.is_popup_window(window) {
        return Flow::Continue;
    }
    let window_id = WindowId(window.id().0 as u64);
    if driver.is_prewarmed_tray_window(window_id) {
        return Flow::Continue;
    }
    if let Some((host_runtime, _)) = driver.resolve_devtools_host_runtime_mut(window_id) {
        if host_runtime.handle_undocked_devtools_a11y_action(
            request.node,
            request.action,
            request.value,
        ) {
            state.pacer.note_activity(Instant::now());
            window.request_redraw();
        }
        return Flow::Continue;
    }
    let Some((runtime, _)) = driver.resolve_host_runtime_mut(window_id) else {
        return Flow::Continue;
    };
    let dirty = runtime.a11y(request.node, request.action, request.value);
    if dirty != DirtyFlags::NONE {
        state.pacer.note_activity(Instant::now());
        window.request_redraw();
    }
    Flow::Continue
}

/// 统一挂载平台唤醒闭包到控制台日志存储与宿主全部运行时实例。
pub(crate) fn drive_attach_waker<D: WindowHostDriver>(
    driver: &mut D,
    waker: Arc<dyn Fn() + Send + Sync>,
) {
    driver.on_attach_waker(&waker);
    crate::console_capture::ConsoleLogStore::global().register_waker(Arc::downgrade(&waker));
    driver.for_each_runtime_mut(|runtime| {
        runtime.set_waker(Arc::new(SignalWaker(Arc::clone(&waker))));
    });
}

/// 统一计算宿主下一次唤醒时间点。
///
/// 若任一窗口存在待执行的延迟复显、延迟隐藏或内容护盾高优先级重绘（ADR-0146），
/// 立即返回 `Some(now)`；否则取运行期离散定时器与宿主附加唤醒的较早者。
pub(crate) fn drive_next_wake<D: WindowHostDriver>(driver: &D) -> Option<Instant> {
    let now = Instant::now();
    if driver.has_urgent_wake() {
        return Some(now);
    }
    let runtime_wake = driver.next_runtime_wake_at(now);
    let extra_wake = driver.extra_next_wake(now);
    match (runtime_wake, extra_wake) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// 统一消费待同步的轻量弹出窗配置请求。
pub(crate) fn drive_take_popup_sync_requests<D: WindowHostDriver>(
    driver: &mut D,
) -> Vec<(u64, PopupWindowConfig)> {
    driver.take_pending_popup_syncs_slot()
}

/// 统一消费待关闭的轻量弹出窗请求。
pub(crate) fn drive_take_popup_close_requests<D: WindowHostDriver>(driver: &mut D) -> Vec<u64> {
    driver.take_pending_popup_closes_slot()
}

/// 统一按优先级消费待创建窗口请求（应用子窗口 → 独立 DevTools 窗口 → 预热托盘菜单窗口）。
pub(crate) fn drive_take_window_request<D: WindowHostDriver>(
    driver: &mut D,
) -> Option<WindowConfig> {
    if let Some(app_window) = driver.take_pending_app_window_request() {
        return Some(app_window);
    }
    if !driver.has_gpu_surface_for_aux_windows() {
        return None;
    }
    if let Some(devtools_window) = driver.take_pending_devtools_window_request() {
        return Some(devtools_window);
    }
    driver.take_pending_tray_prewarm_request()
}

/// 统一消费待关闭窗口 ID 列表。
pub(crate) fn drive_take_window_close_requests<D: WindowHostDriver>(
    driver: &mut D,
) -> Vec<WindowId> {
    driver.take_pending_window_closes_slot()
}

/// 统一消费待同步的浮动窗口 live 状态更新。
pub(crate) fn drive_take_pending_floating_syncs<D: WindowHostDriver>(
    driver: &mut D,
) -> Vec<(WindowId, FloatingLiveSync)> {
    driver.take_pending_floating_syncs_slot()
}

/// 统一消费待同步的窗口内容护盾 live 状态更新。
pub(crate) fn drive_take_pending_shield_syncs<D: WindowHostDriver>(
    driver: &mut D,
) -> Vec<(WindowId, PendingShieldLiveSync)> {
    driver.take_pending_shield_syncs_slot()
}

/// 统一消费待前置激活的窗口 ID 列表。
pub(crate) fn drive_take_pending_window_activations<D: WindowHostDriver>(
    driver: &mut D,
) -> Vec<WindowId> {
    driver.take_pending_window_activations_slot()
}

/// 统一执行平台事件调度前置钩子并路由至具体宿主适配器。
pub(crate) fn drive_event<D: WindowHostDriver>(
    driver: &mut D,
    state: &mut PlatformState,
    window: &NativeWindow,
    event: PlatformEvent,
) -> Flow {
    driver.before_event_or_frame(Instant::now());
    driver.handle_host_event(state, window, event)
}

/// 统一执行帧调度前置钩子与弹出窗短路，再路由至具体宿主适配器。
pub(crate) fn drive_frame<D: WindowHostDriver>(
    driver: &mut D,
    state: &mut PlatformState,
    window: &NativeWindow,
) -> Flow {
    driver.before_event_or_frame(Instant::now());
    if driver.is_popup_window(window) {
        state.pacer.set_animating(false);
        return Flow::Continue;
    }
    driver.handle_host_frame(state, window)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use unbound_math::Vec2;
    use unbound_platform::FramePacer;
    use unbound_platform::window::{Modifiers, MouseButton, PlatformKey};
    use unbound_widgets::ContextKey;

    use super::{
        AppModifiers, CommandStepOutcome, RequestCloseActionResult, RequestCloseDispatchMode,
        SignalWaker, WindowCommandHost, WindowThrottleLifecycle, dispatch_platform_key_input,
        dispatch_window_commands, platform_key_text_input, run_request_close, translate_app_key,
        translate_modifiers, translate_pointer_button, translate_tray_context_key,
    };
    use crate::{
        AppContext, AppEvent, AppKey, AppRuntime, AppWaker, Application, DeferredHideState,
        DeferredRevealState, DirtyFlags, EventOutcome, ViewBuilder, WindowResidencyState,
    };

    struct DummyApp;

    impl Application for DummyApp {
        type State = ();

        fn init(&mut self, _: &mut AppContext) {}

        fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _: &(), _: &mut ViewBuilder<'_>) {}
    }

    #[test]
    fn signal_waker_invokes_callback_and_formats_debug() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&hits);
        let waker = SignalWaker(Arc::new(move || {
            hits_clone.fetch_add(1, Ordering::SeqCst);
        }));
        assert_eq!(format!("{waker:?}"), "SignalWaker");
        waker.wake();
        waker.wake();
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn translate_input_helpers_cover_keys_modifiers_buttons_and_tray_keys() {
        assert_eq!(
            translate_app_key(&PlatformKey::Named("Tab".to_owned())),
            AppKey::Tab
        );
        assert_eq!(
            translate_app_key(&PlatformKey::Named("Space".to_owned())),
            AppKey::Space
        );
        assert_eq!(
            translate_app_key(&PlatformKey::Named("F12".to_owned())),
            AppKey::F(12)
        );
        assert_eq!(
            translate_app_key(&PlatformKey::Character("a".to_owned())),
            AppKey::Character('a')
        );
        assert_eq!(
            translate_app_key(&PlatformKey::Other(99)),
            AppKey::Character('\0')
        );

        let mods = translate_modifiers(Modifiers {
            shift: true,
            control: true,
            alt: false,
            meta: true,
        });
        assert!(mods.shift && mods.ctrl && !mods.alt && mods.meta);

        assert_eq!(
            translate_pointer_button(MouseButton::Left),
            Some(unbound_input::PointerButton::Left)
        );
        assert_eq!(
            translate_pointer_button(MouseButton::Other(1)),
            Some(unbound_input::PointerButton::Back)
        );
        assert_eq!(
            translate_pointer_button(MouseButton::Other(2)),
            Some(unbound_input::PointerButton::Forward)
        );
        assert_eq!(translate_pointer_button(MouseButton::Other(9)), None);

        assert_eq!(
            translate_tray_context_key(&PlatformKey::Named("ArrowUp".to_owned())),
            Some(ContextKey::Up)
        );
        assert_eq!(
            translate_tray_context_key(&PlatformKey::Named("Escape".to_owned())),
            Some(ContextKey::Escape)
        );
        assert_eq!(
            translate_tray_context_key(&PlatformKey::Character("x".to_owned())),
            None
        );
    }

    #[test]
    fn throttle_lifecycle_tracks_suspend_resume_and_visibility_transitions() {
        let mut runtime = AppRuntime::new(DummyApp, Vec2::new(800.0, 600.0));
        let _ = runtime.frame(0.0);
        let mut pacer = FramePacer::new(Duration::from_millis(16));
        let mut was_suspended = false;
        let mut frame_dropped = false;
        let mut swapchain_dirty = false;
        let mut residency = WindowResidencyState::new();
        residency.set_visible(true);
        let mut deferred_reveal = DeferredRevealState::new();
        let mut deferred_hide = DeferredHideState::new();
        let mut content_shield = crate::WindowContentShieldState::new();

        {
            let mut lifecycle = WindowThrottleLifecycle {
                was_suspended: &mut was_suspended,
                frame_dropped: &mut frame_dropped,
                swapchain_dirty: &mut swapchain_dirty,
                residency: &mut residency,
                deferred_reveal: &mut deferred_reveal,
                deferred_hide: &mut deferred_hide,
                content_shield: &mut content_shield,
                runtime: &mut runtime,
            };

            // 休眠态跳帧并标记挂起，恢复可见后首帧返回 resumed = true 并全量失效。
            pacer.set_minimized(true);
            assert_eq!(
                lifecycle.should_skip_frame_for_throttle(&pacer),
                (true, false)
            );
            pacer.set_minimized(false);
            assert_eq!(
                lifecycle.should_skip_frame_for_throttle(&pacer),
                (false, true)
            );
            assert_eq!(
                lifecycle.should_skip_frame_for_throttle(&pacer),
                (false, false)
            );
        }
        assert!(!was_suspended);
        assert!(frame_dropped);
        assert_eq!(runtime.dirty(), DirtyFlags::ALL);

        // 最小化、可见性与遮挡事件流转校验。
        let _ = runtime.frame(0.0);
        frame_dropped = false;
        swapchain_dirty = false;
        {
            let mut lifecycle = WindowThrottleLifecycle {
                was_suspended: &mut was_suspended,
                frame_dropped: &mut frame_dropped,
                swapchain_dirty: &mut swapchain_dirty,
                residency: &mut residency,
                deferred_reveal: &mut deferred_reveal,
                deferred_hide: &mut deferred_hide,
                content_shield: &mut content_shield,
                runtime: &mut runtime,
            };
            assert!(!lifecycle.apply_minimized_event(&mut pacer, true, None));
            assert!(lifecycle.apply_minimized_event(&mut pacer, false, None));
            assert!(!lifecycle.apply_visibility_changed_event(&mut pacer, false, None));
            assert!(lifecycle.apply_visibility_changed_event(&mut pacer, true, None));
            assert!(!lifecycle.apply_occluded_event(&mut pacer, true, None));
            assert!(lifecycle.apply_occluded_event(&mut pacer, false, None));
        }
        assert!(!was_suspended);
        assert!(frame_dropped);
        assert!(swapchain_dirty);
        assert!(residency.is_visible());
        assert_eq!(runtime.dirty(), DirtyFlags::ALL);
    }

    #[test]
    fn throttle_lifecycle_deferred_hide_arms_cancels_and_completes_sleep() {
        let mut runtime = AppRuntime::new(DummyApp, Vec2::new(800.0, 600.0));
        let _ = runtime.frame(0.0);
        let mut pacer = FramePacer::new(Duration::from_millis(16));
        let mut was_suspended = true;
        let mut frame_dropped = false;
        let mut swapchain_dirty = false;
        let mut residency = WindowResidencyState::new();
        residency.set_visible(true);
        let mut deferred_reveal = DeferredRevealState::new();
        let mut deferred_hide = DeferredHideState::new();
        let mut content_shield = crate::WindowContentShieldState::new();
        let now = std::time::Instant::now();

        // 挂起净帧隐藏：取消任何挂起复显、保持可见、解除节流并请求重绘。
        assert!(deferred_reveal.request_show(false, true));
        {
            let mut lifecycle = WindowThrottleLifecycle {
                was_suspended: &mut was_suspended,
                frame_dropped: &mut frame_dropped,
                swapchain_dirty: &mut swapchain_dirty,
                residency: &mut residency,
                deferred_reveal: &mut deferred_reveal,
                deferred_hide: &mut deferred_hide,
                content_shield: &mut content_shield,
                runtime: &mut runtime,
            };
            assert!(lifecycle.arm_deferred_hide(true, now, &mut pacer, None, None));
        }
        assert!(!deferred_reveal.is_pending());
        assert!(deferred_hide.is_pending());
        assert!(residency.is_visible());
        assert!(!was_suspended);
        assert!(frame_dropped);
        assert!(pacer.is_visible());
        assert_eq!(runtime.dirty(), DirtyFlags::ALL);

        // 外部显窗事件到达时立即取消挂起净帧隐藏。
        {
            let mut lifecycle = WindowThrottleLifecycle {
                was_suspended: &mut was_suspended,
                frame_dropped: &mut frame_dropped,
                swapchain_dirty: &mut swapchain_dirty,
                residency: &mut residency,
                deferred_reveal: &mut deferred_reveal,
                deferred_hide: &mut deferred_hide,
                content_shield: &mut content_shield,
                runtime: &mut runtime,
            };
            assert!(lifecycle.apply_visibility_changed_event(&mut pacer, true, None));
        }
        assert!(!deferred_hide.is_pending());

        // 再次挂起并在干净帧 present 消费后切入隐藏与休眠态。
        {
            let mut lifecycle = WindowThrottleLifecycle {
                was_suspended: &mut was_suspended,
                frame_dropped: &mut frame_dropped,
                swapchain_dirty: &mut swapchain_dirty,
                residency: &mut residency,
                deferred_reveal: &mut deferred_reveal,
                deferred_hide: &mut deferred_hide,
                content_shield: &mut content_shield,
                runtime: &mut runtime,
            };
            assert!(lifecycle.arm_deferred_hide(true, now, &mut pacer, None, None));
            assert!(lifecycle.deferred_hide.on_frame_presented());
            lifecycle.apply_deferred_hide_completion(None, Some(&mut pacer), None);
        }
        assert!(!deferred_hide.is_pending());
        assert!(!residency.is_visible());
        assert!(was_suspended);
        assert!(!pacer.is_visible());
        assert!(!pacer.animating());
    }

    #[test]
    fn platform_key_text_input_filters_modifiers_and_control_chars() {
        let plain = AppModifiers::default();
        let shift = AppModifiers {
            shift: true,
            ..AppModifiers::default()
        };
        let ctrl = AppModifiers {
            ctrl: true,
            ..AppModifiers::default()
        };
        let alt = AppModifiers {
            alt: true,
            ..AppModifiers::default()
        };
        let meta = AppModifiers {
            meta: true,
            ..AppModifiers::default()
        };

        assert_eq!(
            platform_key_text_input(&PlatformKey::Character("a".to_owned()), plain),
            Some("a")
        );
        assert_eq!(
            platform_key_text_input(&PlatformKey::Character("A".to_owned()), shift),
            Some("A")
        );
        for sym in ["!", "@", "#", "_"] {
            assert_eq!(
                platform_key_text_input(&PlatformKey::Character(sym.to_owned()), shift),
                Some(sym)
            );
        }
        assert_eq!(
            platform_key_text_input(&PlatformKey::Named("Space".to_owned()), plain),
            Some(" ")
        );
        assert_eq!(
            platform_key_text_input(&PlatformKey::Character("a".to_owned()), ctrl),
            None
        );
        assert_eq!(
            platform_key_text_input(&PlatformKey::Character("a".to_owned()), alt),
            None
        );
        assert_eq!(
            platform_key_text_input(&PlatformKey::Character("a".to_owned()), meta),
            None
        );
        assert_eq!(
            platform_key_text_input(&PlatformKey::Character(String::new()), plain),
            None
        );
        assert_eq!(
            platform_key_text_input(&PlatformKey::Character("\n".to_owned()), plain),
            None
        );
        assert_eq!(
            platform_key_text_input(&PlatformKey::Named("Enter".to_owned()), plain),
            None
        );
    }

    #[test]
    fn dispatch_platform_key_input_delivers_once_across_all_text_widgets() {
        use unbound_widgets::{
            AddressBarDesc, AddressBarState, NavigationViewDesc, NavigationViewState,
            PasswordBoxDesc, PasswordBoxState, TextEditState, TextInputDesc,
        };

        const TXT_KEY: u64 = 5101;
        const PWD_KEY: u64 = 5102;
        const ADDR_KEY: u64 = 5103;
        const NAV_KEY: u64 = 5104;

        #[derive(Default)]
        struct TextWidgetsApp;

        #[derive(Default)]
        struct TextWidgetsState {
            consume_shortcut_k: bool,
        }

        impl Application for TextWidgetsApp {
            type State = TextWidgetsState;

            fn init(&mut self, _ctx: &mut crate::AppContext) -> Self::State {
                TextWidgetsState::default()
            }

            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: crate::AppEvent,
                _ctx: &mut crate::AppContext,
            ) -> crate::EventOutcome {
                if state.consume_shortcut_k
                    && matches!(
                        event,
                        crate::AppEvent::Key {
                            key: AppKey::Character('k'),
                            pressed: true,
                            ..
                        }
                    )
                {
                    return crate::EventOutcome::new(DirtyFlags::PAINT).stop();
                }
                crate::EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, view: &mut crate::ViewBuilder) {
                view.column(5100, |col| {
                    col.text_input(TXT_KEY, TextInputDesc::text(""));
                    col.add(
                        PWD_KEY,
                        PasswordBoxDesc::new(unbound_math::Rect::new(0.0, 0.0, 200.0, 32.0)),
                    );
                    col.add(
                        ADDR_KEY,
                        AddressBarDesc::new(
                            unbound_math::Rect::new(0.0, 0.0, 420.0, 34.0),
                            vec!["Root".to_owned()],
                        ),
                    );
                    col.add(
                        NAV_KEY,
                        NavigationViewDesc::new(
                            unbound_math::Rect::new(0.0, 0.0, 600.0, 320.0),
                            Vec::new(),
                        ),
                    );
                });
            }
        }

        let mut rt = AppRuntime::new(TextWidgetsApp, Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);

        let plain = AppModifiers::default();
        let shift = AppModifiers {
            shift: true,
            ..AppModifiers::default()
        };
        let ctrl = AppModifiers {
            ctrl: true,
            ..AppModifiers::default()
        };
        let meta = AppModifiers {
            meta: true,
            ..AppModifiers::default()
        };

        // 1. TextInput：大小写、Shift 符号与空格各精确插入 1 次；抬起与修饰键不得插入。
        rt.focus_node(Some(TXT_KEY));
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("a".into()),
            true,
            plain,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("a".into()),
            false,
            plain,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("A".into()),
            true,
            shift,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("!".into()),
            true,
            shift,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("@".into()),
            true,
            shift,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("#".into()),
            true,
            shift,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("_".into()),
            true,
            shift,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Named("Space".into()),
            true,
            plain,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("x".into()),
            true,
            ctrl,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("x".into()),
            true,
            meta,
            false,
        );
        assert_eq!(
            rt.state_store()
                .get::<TextEditState>(TXT_KEY)
                .map(TextEditState::text),
            Some("aA!@#_ ")
        );

        // Ctrl+Z 撤销整组连续插入后，Ctrl+Y（统一命令系统 `TEXT_REDO` 默认绑定）应触发重做。
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("z".into()),
            true,
            ctrl,
            false,
        );
        assert_eq!(
            rt.state_store()
                .get::<TextEditState>(TXT_KEY)
                .map(TextEditState::text),
            Some("")
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("y".into()),
            true,
            ctrl,
            false,
        );
        assert_eq!(
            rt.state_store()
                .get::<TextEditState>(TXT_KEY)
                .map(TextEditState::text),
            Some("aA!@#_ ")
        );

        // 应用层显式 Propagation::Stop 消费快捷键时，绝不得补发文本。
        rt.state_mut().consume_shortcut_k = true;
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("k".into()),
            true,
            plain,
            false,
        );
        assert_eq!(
            rt.state_store()
                .get::<TextEditState>(TXT_KEY)
                .map(TextEditState::text),
            Some("aA!@#_ ")
        );
        rt.state_mut().consume_shortcut_k = false;

        // 2. PasswordBox：普通字符、Shift 符号与空格各精确插入 1 次（严防 KeyDown + Text 双重插入）。
        rt.focus_node(Some(PWD_KEY));
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("p".into()),
            true,
            plain,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("W".into()),
            true,
            shift,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("!".into()),
            true,
            shift,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Named("Space".into()),
            true,
            plain,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("m".into()),
            true,
            meta,
            false,
        );
        assert_eq!(
            rt.state_store()
                .get::<PasswordBoxState>(PWD_KEY)
                .map(|st| st.text.as_str()),
            Some("pW! ")
        );

        // 3. AddressBar（编辑态）：普通字符、Shift 符号与空格各精确插入 1 次（防重复插入）。
        rt.focus_node(Some(ADDR_KEY));
        rt.context()
            .state_store_mut()
            .entry::<AddressBarState>(ADDR_KEY)
            .editing = true;
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("a".into()),
            true,
            plain,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("B".into()),
            true,
            shift,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("_".into()),
            true,
            shift,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Named("Space".into()),
            true,
            plain,
            false,
        );
        assert_eq!(
            rt.state_store()
                .get::<AddressBarState>(ADDR_KEY)
                .map(AddressBarState::current_edit_text),
            Some("aB_ ")
        );

        // 4. NavigationView（搜索态）：普通字符、Shift 符号与空格各精确插入 1 次。
        rt.focus_node(Some(NAV_KEY));
        {
            let mut store = rt.context().state_store_mut();
            let nav_state = store.entry::<NavigationViewState>(NAV_KEY);
            nav_state.search_focused = true;
            nav_state.search_box.focused = true;
        }
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("s".into()),
            true,
            plain,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Character("Q".into()),
            true,
            shift,
            false,
        );
        let _ = dispatch_platform_key_input(
            &mut rt,
            &PlatformKey::Named("Space".into()),
            true,
            plain,
            false,
        );
        assert_eq!(
            rt.state_store()
                .get::<NavigationViewState>(NAV_KEY)
                .map(|st| st.search_box.query()),
            Some("sQ ")
        );
    }

    #[test]
    fn software_rasterizer_forces_opaque_composite_alpha_and_skips_initial_backdrop_extension() {
        use super::{
            CompositeAlphaMode, SurfaceAlpha, WindowBackdropMaterial,
            resolve_effective_composite_alpha, resolve_initial_backdrop_extension,
        };
        // 软光栅（如 Windows + Mesa Lavapipe / VK_PHYSICAL_DEVICE_TYPE_CPU）即使驱动宣称支持预乘，
        // 也必须回退为 Opaque，防止 DWM 玻璃延伸与 GDI alpha=0 冲突导致窗口全透明隐形。
        assert_eq!(
            resolve_effective_composite_alpha(SurfaceAlpha::PreMultiplied, true, true),
            CompositeAlphaMode::Opaque
        );
        assert_eq!(
            resolve_effective_composite_alpha(SurfaceAlpha::PreMultiplied, false, true),
            CompositeAlphaMode::Opaque
        );
        // 硬件 GPU 按表面能力决策。
        assert_eq!(
            resolve_effective_composite_alpha(SurfaceAlpha::PreMultiplied, true, false),
            CompositeAlphaMode::PreMultiplied
        );
        assert_eq!(
            resolve_effective_composite_alpha(SurfaceAlpha::PreMultiplied, false, false),
            CompositeAlphaMode::Opaque
        );
        assert_eq!(
            resolve_effective_composite_alpha(SurfaceAlpha::Opaque, true, false),
            CompositeAlphaMode::Opaque
        );

        // 软光栅、非预乘表面、或运行时显式关闭材质（即使 config.backdrop 为 Tabbed）均不得预标记扩展。
        assert_eq!(
            resolve_initial_backdrop_extension(
                Some(WindowBackdropMaterial::Tabbed),
                Some(WindowBackdropMaterial::Tabbed),
                true,
                true,
            ),
            None
        );
        assert_eq!(
            resolve_initial_backdrop_extension(
                Some(WindowBackdropMaterial::Tabbed),
                Some(WindowBackdropMaterial::Tabbed),
                false,
                false,
            ),
            None
        );
        assert_eq!(
            resolve_initial_backdrop_extension(
                Some(WindowBackdropMaterial::None),
                Some(WindowBackdropMaterial::Tabbed),
                true,
                false,
            ),
            None
        );
        assert_eq!(
            resolve_initial_backdrop_extension(
                Some(WindowBackdropMaterial::Tabbed),
                None,
                true,
                false,
            ),
            Some(WindowBackdropMaterial::Tabbed)
        );
    }

    #[test]
    fn high_contrast_selects_dark_window_icon() {
        use super::{ThemeKind, is_dark_window_icon_theme};
        assert!(!is_dark_window_icon_theme(ThemeKind::Light));
        assert!(is_dark_window_icon_theme(ThemeKind::Dark));
        assert!(is_dark_window_icon_theme(ThemeKind::HighContrast));
    }

    #[test]
    fn resolve_frame_anim_dt_clamps_idle_wake_to_single_frame() {
        use super::resolve_frame_anim_dt;

        let frame_cap = 1.0_f32 / 60.0;
        // 空闲唤醒时，超长间隔与 0.1s 均钳制至 1/60s，避免首帧吃掉短动画行程。
        assert!((resolve_frame_anim_dt(2.5, false) - frame_cap).abs() < f32::EPSILON);
        assert!((resolve_frame_anim_dt(0.1, false) - frame_cap).abs() < f32::EPSILON);
        assert!((resolve_frame_anim_dt(frame_cap, false) - frame_cap).abs() < f32::EPSILON);

        // 小于 1/60s 的正常高刷间隔应原样保留，确保 > 0.0 的有效推进。
        let sub_frame = resolve_frame_anim_dt(0.008, false);
        assert!((sub_frame - 0.008).abs() < f32::EPSILON);
        assert!(sub_frame > 0.0 && sub_frame < frame_cap);

        // 零步长原样返回 0.0。
        assert_eq!(resolve_frame_anim_dt(0.0, false), 0.0);
    }

    #[test]
    fn resolve_frame_anim_dt_preserves_and_caps_continuous_animation() {
        use super::resolve_frame_anim_dt;

        // 持续动画态保留 0.1s 以内的真实步长，超过 0.1s 钳制至 0.1s 防止卡顿帧过冲。
        assert!((resolve_frame_anim_dt(0.05, true) - 0.05).abs() < f32::EPSILON);
        assert!((resolve_frame_anim_dt(0.1, true) - 0.1).abs() < f32::EPSILON);
        assert!((resolve_frame_anim_dt(0.25, true) - 0.1).abs() < f32::EPSILON);
        assert_eq!(resolve_frame_anim_dt(0.0, true), 0.0);
    }

    #[test]
    fn resolve_frame_anim_dt_guards_negative_and_non_finite_inputs() {
        use super::resolve_frame_anim_dt;

        let frame_cap = 1.0_f32 / 60.0;
        for was_animating in [false, true] {
            for bad in [-0.1_f32, -0.0_f32, f32::NAN, f32::NEG_INFINITY] {
                let dt = resolve_frame_anim_dt(bad, was_animating);
                assert!(
                    dt.is_finite() && dt >= 0.0,
                    "expected finite non-negative dt for input {bad} (was_animating={was_animating}), got {dt}"
                );
                assert_eq!(dt, 0.0);
            }
        }

        // 正无穷应按当前模式钳制到合法上限，不产生 NaN 或无穷大。
        let idle_inf = resolve_frame_anim_dt(f32::INFINITY, false);
        assert!(idle_inf.is_finite());
        assert!((idle_inf - frame_cap).abs() < f32::EPSILON);

        let active_inf = resolve_frame_anim_dt(f32::INFINITY, true);
        assert!(active_inf.is_finite());
        assert!((active_inf - 0.1).abs() < f32::EPSILON);
    }

    #[test]
    fn system_session_event_wakes_immediately_and_arms_shield_swapchain_flush() {
        let mut pacer = FramePacer::new(Duration::from_millis(16));
        pacer.set_visible(true);

        let mut was_suspended = false;
        let mut frame_dropped = false;
        let mut swapchain_dirty = false;
        let mut residency = crate::WindowResidencyState::new();
        let mut deferred_reveal = crate::DeferredRevealState::new();
        let mut deferred_hide = crate::DeferredHideState::new();
        let mut content_shield = crate::WindowContentShieldState::new();
        content_shield.set_policy(unbound_platform::WindowContentShieldPolicy {
            cloak_on_session_lock: true,
            cloak_on_power_suspend: true,
            ..unbound_platform::WindowContentShieldPolicy::disabled()
        });
        let _ = content_shield.set_active(true);
        let mut runtime = crate::AppRuntime::new(DummyApp, Vec2::new(800.0, 600.0));

        let mut lifecycle = WindowThrottleLifecycle {
            was_suspended: &mut was_suspended,
            frame_dropped: &mut frame_dropped,
            swapchain_dirty: &mut swapchain_dirty,
            residency: &mut residency,
            deferred_reveal: &mut deferred_reveal,
            deferred_hide: &mut deferred_hide,
            content_shield: &mut content_shield,
            runtime: &mut runtime,
        };

        // 1. 会话锁定/恢复：通过 request_immediate 立即唤醒帧节拍器，标记 swapchain_dirty，并武装 3 缓冲冲刷。
        assert!(lifecycle.apply_system_session_event_with_buffer_count(
            &mut pacer,
            unbound_platform::SystemSessionEvent::SessionLocked,
            3,
            None,
        ));
        assert!(pacer.next_wake(std::time::Instant::now()).is_some());
        assert!(*lifecycle.swapchain_dirty);
        assert_eq!(
            lifecycle.content_shield.pending_flush_mode(),
            crate::SwapchainFlushMode::RecreateOrFlushAllBuffers {
                required_clean_presents: 3,
                completed_clean_presents: 0,
            }
        );

        // 2. 锁屏静默态下不得开启高优先级忙等重绘，维持 0-FPS 休眠。
        assert!(
            !lifecycle.has_high_priority_redraw_channel(),
            "SessionLocked dormant state must not enable high-priority busy redraw"
        );

        // 3. 收到 SessionUnlocked 进入 CloakBeforeReveal 后，即使 pacer 处于挂起态，高优先级重绘通道也必须绕过节流。
        assert!(lifecycle.apply_system_session_event_with_buffer_count(
            &mut pacer,
            unbound_platform::SystemSessionEvent::SessionUnlocked,
            3,
            None,
        ));
        pacer.set_visible(false);
        assert!(pacer.is_suspended());
        assert!(lifecycle.has_high_priority_redraw_channel());
        let (skip, _resumed) = lifecycle.should_skip_frame_for_throttle(&pacer);
        assert!(
            !skip,
            "shield clean-present flush must bypass pacer.is_suspended() without throttling"
        );
    }

    #[test]
    fn visibility_changed_echo_does_not_cancel_cloak_before_reveal() {
        let mut pacer = FramePacer::new(Duration::from_millis(16));
        let mut was_suspended = false;
        let mut frame_dropped = false;
        let mut swapchain_dirty = false;
        let mut residency = crate::WindowResidencyState::new();
        let mut deferred_reveal = crate::DeferredRevealState::new();
        let mut deferred_hide = crate::DeferredHideState::new();
        let mut content_shield = crate::WindowContentShieldState::new();
        let _ = content_shield.set_active(true);
        content_shield.arm_cloak_before_reveal(std::time::Instant::now(), 2, false);
        assert!(deferred_reveal.request_cloaked_reveal(true, true));
        let mut runtime = crate::AppRuntime::new(DummyApp, Vec2::new(800.0, 600.0));

        let mut lifecycle = WindowThrottleLifecycle {
            was_suspended: &mut was_suspended,
            frame_dropped: &mut frame_dropped,
            swapchain_dirty: &mut swapchain_dirty,
            residency: &mut residency,
            deferred_reveal: &mut deferred_reveal,
            deferred_hide: &mut deferred_hide,
            content_shield: &mut content_shield,
            runtime: &mut runtime,
        };

        // 在 DWMWA_CLOAK = TRUE 掩护下触发的 WS_VISIBLE 回声事件不得提前取消 CloakBeforeReveal。
        let _ = lifecycle.apply_visibility_changed_event(&mut pacer, true, None);
        assert!(lifecycle.deferred_reveal.is_pending());
        assert!(lifecycle.deferred_reveal.is_cloak_before_reveal());
    }

    #[test]
    fn minimized_session_unlock_and_power_resume_keep_cloak_without_arming_deadline() {
        let mut pacer = FramePacer::new(Duration::from_millis(16));
        let mut was_suspended = false;
        let mut frame_dropped = false;
        let mut swapchain_dirty = false;
        let mut residency = crate::WindowResidencyState::new();
        let mut deferred_reveal = crate::DeferredRevealState::new();
        let mut deferred_hide = crate::DeferredHideState::new();
        let mut content_shield = crate::WindowContentShieldState::new();
        content_shield.set_policy(unbound_platform::WindowContentShieldPolicy {
            cloak_on_minimize: true,
            cloak_on_session_lock: true,
            cloak_on_power_suspend: true,
            ..unbound_platform::WindowContentShieldPolicy::disabled()
        });
        let _ = content_shield.set_active(true);
        let mut runtime = crate::AppRuntime::new(DummyApp, Vec2::new(800.0, 600.0));

        let mut lifecycle = WindowThrottleLifecycle {
            was_suspended: &mut was_suspended,
            frame_dropped: &mut frame_dropped,
            swapchain_dirty: &mut swapchain_dirty,
            residency: &mut residency,
            deferred_reveal: &mut deferred_reveal,
            deferred_hide: &mut deferred_hide,
            content_shield: &mut content_shield,
            runtime: &mut runtime,
        };

        // 1. 窗口先最小化并进入 Cloak 态。
        assert!(!lifecycle.apply_minimized_event(&mut pacer, true, None));
        assert!(pacer.is_minimized());
        assert!(lifecycle.content_shield.is_cloaked());
        assert!(
            lifecycle
                .content_shield
                .needs_clean_present_before_uncloak()
        );

        // 2. 最小化期间收到锁屏解锁或电源唤醒：严禁提前武装 160ms reveal_deadline 或 deferred_reveal。
        let _ = lifecycle.apply_system_session_event_with_buffer_count(
            &mut pacer,
            unbound_platform::SystemSessionEvent::SessionLocked,
            3,
            None,
        );
        let _ = lifecycle.apply_system_session_event_with_buffer_count(
            &mut pacer,
            unbound_platform::SystemSessionEvent::SessionUnlocked,
            3,
            None,
        );
        let _ = lifecycle.apply_system_session_event_with_buffer_count(
            &mut pacer,
            unbound_platform::SystemSessionEvent::PowerResumed,
            3,
            None,
        );
        assert!(
            lifecycle.content_shield.reveal_deadline().is_none(),
            "minimized window must not arm reveal_deadline on SessionUnlocked/PowerResumed"
        );
        assert!(
            !lifecycle.deferred_reveal.is_pending(),
            "minimized window must not arm deferred_reveal on SessionUnlocked/PowerResumed"
        );
        assert!(lifecycle.content_shield.is_cloaked());
        assert!(
            lifecycle
                .content_shield
                .needs_clean_present_before_uncloak()
        );

        // 3. 真正从任务栏恢复（Minimized(false)）时才进入 CloakBeforeReveal。
        assert!(lifecycle.apply_minimized_event(&mut pacer, false, None));
        assert!(lifecycle.content_shield.reveal_deadline().is_some());
        assert!(lifecycle.deferred_reveal.is_pending());
        assert!(lifecycle.deferred_reveal.is_cloak_before_reveal());
        assert!(lifecycle.deferred_reveal.is_shield_protected());
    }

    #[test]
    fn shared_apply_content_shield_active_obscured_arms_cloak_and_flush() {
        let mut pacer = FramePacer::new(Duration::from_millis(16));
        let mut was_suspended = false;
        let mut frame_dropped = false;
        let mut swapchain_dirty = false;
        let mut residency = crate::WindowResidencyState::new();
        let mut deferred_reveal = crate::DeferredRevealState::new();
        let mut deferred_hide = crate::DeferredHideState::new();
        let mut content_shield = crate::WindowContentShieldState::new();
        let mut runtime = crate::AppRuntime::new(DummyApp, Vec2::new(800.0, 600.0));

        let mut lifecycle = WindowThrottleLifecycle {
            was_suspended: &mut was_suspended,
            frame_dropped: &mut frame_dropped,
            swapchain_dirty: &mut swapchain_dirty,
            residency: &mut residency,
            deferred_reveal: &mut deferred_reveal,
            deferred_hide: &mut deferred_hide,
            content_shield: &mut content_shield,
            runtime: &mut runtime,
        };

        // 后台/遮挡（非最小化）期间激活护盾：必须同步置位 Cloak、swapchain_dirty 与三缓冲冲刷。
        let outcome = lifecycle.apply_content_shield_active(
            true,
            None,
            3,
            false,
            true,
            true,
            Some(&mut pacer),
            None,
            None,
        );
        assert!(outcome.cloaked_inactive_or_obscured);
        assert!(outcome.touched_shield);
        assert!(lifecycle.content_shield.is_cloaked());
        assert!(
            lifecycle
                .content_shield
                .needs_clean_present_before_uncloak()
        );
        assert!(*lifecycle.swapchain_dirty);
        assert_eq!(
            lifecycle.content_shield.pending_flush_mode(),
            crate::SwapchainFlushMode::RecreateOrFlushAllBuffers {
                required_clean_presents: 3,
                completed_clean_presents: 0,
            }
        );
    }

    #[test]
    fn shared_apply_content_shield_deactivation_enforces_invariants_and_zero_intrusion() {
        let mut pacer = FramePacer::new(Duration::from_millis(16));
        let mut was_suspended = false;
        let mut frame_dropped = false;
        let mut swapchain_dirty = false;
        let mut residency = crate::WindowResidencyState::new();
        let mut deferred_reveal = crate::DeferredRevealState::new();
        let mut deferred_hide = crate::DeferredHideState::new();
        let mut content_shield = crate::WindowContentShieldState::new();
        let mut runtime = crate::AppRuntime::new(DummyApp, Vec2::new(800.0, 600.0));

        // 1. 普通未启用护盾窗口即使处于隐藏/最小化/遮挡态收到失活指令，也保持零介入。
        residency.set_visible(false);
        {
            let mut lifecycle = WindowThrottleLifecycle {
                was_suspended: &mut was_suspended,
                frame_dropped: &mut frame_dropped,
                swapchain_dirty: &mut swapchain_dirty,
                residency: &mut residency,
                deferred_reveal: &mut deferred_reveal,
                deferred_hide: &mut deferred_hide,
                content_shield: &mut content_shield,
                runtime: &mut runtime,
            };
            let outcome = lifecycle.apply_content_shield_active(
                false,
                None,
                3,
                true,
                true,
                true,
                Some(&mut pacer),
                None,
                None,
            );
            assert!(!outcome.cloaked_inactive_or_obscured);
            assert!(!outcome.touched_shield);
            assert!(!lifecycle.content_shield.is_cloaked());
            assert!(
                !lifecycle
                    .content_shield
                    .needs_clean_present_before_uncloak()
            );
            assert_eq!(
                lifecycle.content_shield.pending_flush_mode(),
                crate::SwapchainFlushMode::None
            );
            assert!(!*lifecycle.swapchain_dirty);
        }

        // 2. 不变量 2（非最小化遮挡路径）：可见但被遮挡时从 active=true 失活，自动补挂 Cloak + 三缓冲冲刷 + swapchain_dirty。
        residency.set_visible(true);
        let _ = content_shield.set_active(true);
        {
            let mut lifecycle = WindowThrottleLifecycle {
                was_suspended: &mut was_suspended,
                frame_dropped: &mut frame_dropped,
                swapchain_dirty: &mut swapchain_dirty,
                residency: &mut residency,
                deferred_reveal: &mut deferred_reveal,
                deferred_hide: &mut deferred_hide,
                content_shield: &mut content_shield,
                runtime: &mut runtime,
            };
            let outcome = lifecycle.apply_content_shield_active(
                false,
                None,
                3,
                false,
                true,
                true,
                Some(&mut pacer),
                None,
                None,
            );
            assert!(outcome.cloaked_inactive_or_obscured);
            assert!(outcome.touched_shield);
            assert!(!lifecycle.content_shield.is_active());
            assert!(lifecycle.content_shield.is_cloaked());
            assert!(
                lifecycle
                    .content_shield
                    .needs_clean_present_before_uncloak()
            );
            assert!(*lifecycle.swapchain_dirty);
            assert_eq!(
                lifecycle.content_shield.pending_flush_mode(),
                crate::SwapchainFlushMode::RecreateOrFlushAllBuffers {
                    required_clean_presents: 3,
                    completed_clean_presents: 0,
                }
            );
        }

        // 3. 不变量 2（最小化/隐藏路径）：隐藏态从 active=true 失活，自动补挂 Cloak + 单帧净帧门控。
        let mut content_shield_hidden = crate::WindowContentShieldState::new();
        let _ = content_shield_hidden.set_active(true);
        swapchain_dirty = false;
        residency.set_visible(false);
        {
            let mut lifecycle = WindowThrottleLifecycle {
                was_suspended: &mut was_suspended,
                frame_dropped: &mut frame_dropped,
                swapchain_dirty: &mut swapchain_dirty,
                residency: &mut residency,
                deferred_reveal: &mut deferred_reveal,
                deferred_hide: &mut deferred_hide,
                content_shield: &mut content_shield_hidden,
                runtime: &mut runtime,
            };
            let outcome = lifecycle.apply_content_shield_active(
                false,
                None,
                3,
                false,
                false,
                true,
                Some(&mut pacer),
                None,
                None,
            );
            assert!(outcome.cloaked_inactive_or_obscured);
            assert!(outcome.touched_shield);
            assert!(!lifecycle.content_shield.is_active());
            assert!(lifecycle.content_shield.is_cloaked());
            assert!(
                lifecycle
                    .content_shield
                    .needs_clean_present_before_uncloak()
            );
            assert_eq!(
                lifecycle.content_shield.pending_flush_mode(),
                crate::SwapchainFlushMode::SingleCleanPresent
            );
        }

        // 4. 不变量 1（待净帧/隐身过渡期失活）：前台已可见但处于 CloakBeforeReveal，失活仅更新 active=false，保留 Cloak 与门控。
        let mut content_shield_defer = crate::WindowContentShieldState::new();
        let _ = content_shield_defer.set_active(true);
        content_shield_defer.arm_cloak_before_reveal(std::time::Instant::now(), 3, false);
        residency.set_visible(true);
        was_suspended = false;
        {
            let mut lifecycle = WindowThrottleLifecycle {
                was_suspended: &mut was_suspended,
                frame_dropped: &mut frame_dropped,
                swapchain_dirty: &mut swapchain_dirty,
                residency: &mut residency,
                deferred_reveal: &mut deferred_reveal,
                deferred_hide: &mut deferred_hide,
                content_shield: &mut content_shield_defer,
                runtime: &mut runtime,
            };
            let outcome = lifecycle.apply_content_shield_active(
                false,
                None,
                3,
                false,
                false,
                false,
                Some(&mut pacer),
                None,
                None,
            );
            assert!(!outcome.cloaked_inactive_or_obscured);
            assert!(outcome.touched_shield);
            assert!(!lifecycle.content_shield.is_active());
            assert!(lifecycle.content_shield.is_cloaked());
            assert!(
                lifecycle
                    .content_shield
                    .needs_clean_present_before_uncloak()
            );
            assert!(lifecycle.content_shield.requires_cloak_before_reveal());
        }

        // 5. 不变量 3（前台正常可见失活）：未遮挡、未最小化、未 Cloak 且无待净帧门控，正常失活且不施加 Cloak。
        let mut content_shield_fg = crate::WindowContentShieldState::new();
        let _ = content_shield_fg.set_active(true);
        {
            let mut lifecycle = WindowThrottleLifecycle {
                was_suspended: &mut was_suspended,
                frame_dropped: &mut frame_dropped,
                swapchain_dirty: &mut swapchain_dirty,
                residency: &mut residency,
                deferred_reveal: &mut deferred_reveal,
                deferred_hide: &mut deferred_hide,
                content_shield: &mut content_shield_fg,
                runtime: &mut runtime,
            };
            let outcome = lifecycle.apply_content_shield_active(
                false,
                None,
                3,
                false,
                false,
                false,
                Some(&mut pacer),
                None,
                None,
            );
            assert!(!outcome.cloaked_inactive_or_obscured);
            assert!(outcome.touched_shield);
            assert!(!lifecycle.content_shield.is_active());
            assert!(!lifecycle.content_shield.is_cloaked());
            assert!(
                !lifecycle
                    .content_shield
                    .needs_clean_present_before_uncloak()
            );
            assert_eq!(
                lifecycle.content_shield.pending_flush_mode(),
                crate::SwapchainFlushMode::None
            );
        }
    }

    #[test]
    fn native_cloaked_recovery_arms_deferred_reveal_and_disables_iconic_after_clean_present() {
        use unbound_platform::{NativeWindow, PlatformState, SystemSessionEvent};

        let cfg = unbound_platform::WindowConfig::default();
        let mut state = PlatformState::new(
            &cfg,
            unbound_platform::Extent::new(800, 600),
            unbound_platform::PresentWaitPolicy::from_extensions(&[]),
        );
        let mut pacer = FramePacer::new(Duration::from_millis(16));
        let mut was_suspended = false;
        let mut frame_dropped = false;
        let mut swapchain_dirty = false;
        let mut residency = crate::WindowResidencyState::new();
        let mut deferred_reveal = crate::DeferredRevealState::new();
        let mut deferred_hide = crate::DeferredHideState::new();
        let mut content_shield = crate::WindowContentShieldState::new();
        let mut runtime = crate::AppRuntime::new(DummyApp, Vec2::new(800.0, 600.0));

        // 模拟跨窗实时同步竞态：应用层 content_shield.active 已为 false 且未置位 cloaked，
        // 但原生窗口已由 backend.rs / WndProc 置位 Cloak + needs_clean_present_before_uncloak 并保持 Iconic。
        let window = NativeWindow::new_headless_stub();
        let spec = unbound_platform::IconicPlaceholderSpec::solid([22, 26, 32, 255]);
        let _ = window.set_iconic_representation(true, Some(spec));
        let _ = window.set_dwm_cloaked(true);
        window.set_needs_clean_present_before_uncloak(true);
        assert!(!content_shield.is_active());
        assert!(!content_shield.requires_cloak_before_reveal());

        let mut lifecycle = WindowThrottleLifecycle {
            was_suspended: &mut was_suspended,
            frame_dropped: &mut frame_dropped,
            swapchain_dirty: &mut swapchain_dirty,
            residency: &mut residency,
            deferred_reveal: &mut deferred_reveal,
            deferred_hide: &mut deferred_hide,
            content_shield: &mut content_shield,
            runtime: &mut runtime,
        };

        // 1. Minimized(false) 恢复入口必须先同步原生 Cloak/净帧标志，武装 deferred_reveal，并保持 Iconic。
        assert!(lifecycle.apply_minimized_event(&mut pacer, false, Some(&window)));
        assert!(lifecycle.content_shield.is_cloaked());
        assert!(
            lifecycle
                .content_shield
                .needs_clean_present_before_uncloak()
        );
        assert!(lifecycle.deferred_reveal.is_pending());
        assert!(lifecycle.deferred_reveal.is_cloak_before_reveal());
        assert!(window.is_iconic_representation_enabled());

        // 2. 干净帧呈像收口后解除 Cloak，且因 active == false 自动关闭 Iconic 占位。
        let action = lifecycle.finish_deferred_reveal(
            &mut state,
            Some(&mut pacer),
            &window,
            false,
            false,
            true,
            false,
            || true,
        );
        assert!(action.is_some());
        assert!(!window.is_dwm_cloaked());
        assert!(!window.needs_clean_present_before_uncloak());
        assert!(
            !window.is_iconic_representation_enabled(),
            "Iconic representation must be automatically disabled upon uncloak when active == false"
        );

        // 3. 覆盖其余三个恢复入口（Occluded(false)、VisibilityChanged(true)、SessionUnlocked）均能同步原生 Cloak 标志。
        for case in 0..3 {
            let mut local_shield = crate::WindowContentShieldState::new();
            let mut local_reveal = crate::DeferredRevealState::new();
            let mut local_residency = crate::WindowResidencyState::new();
            let mut local_pacer = FramePacer::new(Duration::from_millis(16));
            let win = NativeWindow::new_headless_stub();
            let _ = win.set_iconic_representation(true, Some(spec));
            let _ = win.set_dwm_cloaked(true);
            win.set_needs_clean_present_before_uncloak(true);

            let mut lc = WindowThrottleLifecycle {
                was_suspended: &mut was_suspended,
                frame_dropped: &mut frame_dropped,
                swapchain_dirty: &mut swapchain_dirty,
                residency: &mut local_residency,
                deferred_reveal: &mut local_reveal,
                deferred_hide: &mut deferred_hide,
                content_shield: &mut local_shield,
                runtime: &mut runtime,
            };
            match case {
                0 => {
                    let _ = lc.apply_occluded_event(&mut local_pacer, false, Some(&win));
                }
                1 => {
                    let _ = lc.apply_visibility_changed_event(&mut local_pacer, true, Some(&win));
                }
                _ => {
                    let _ = lc.apply_system_session_event_with_buffer_count(
                        &mut local_pacer,
                        SystemSessionEvent::SessionUnlocked,
                        3,
                        Some(&win),
                    );
                }
            }
            assert!(
                lc.deferred_reveal.is_pending(),
                "recovery entry {case} must arm deferred_reveal when native window is cloaked"
            );
            assert!(lc.content_shield.is_cloaked());
            assert!(win.is_iconic_representation_enabled());
        }
    }

    struct FakeCommandHost {
        batches: std::collections::VecDeque<Vec<crate::WindowCommand>>,
        mode: RequestCloseDispatchMode,
        close_action: RequestCloseActionResult,
        exit_now_on_fallback: bool,
        self_closing: bool,
        abort_after_nested: bool,
        request_close_calls: usize,
        fallback_calls: usize,
        dispatched: Vec<&'static str>,
    }

    impl FakeCommandHost {
        fn new(
            batches: Vec<Vec<crate::WindowCommand>>,
            mode: RequestCloseDispatchMode,
            close_action: RequestCloseActionResult,
        ) -> Self {
            Self {
                batches: batches.into_iter().collect(),
                mode,
                close_action,
                exit_now_on_fallback: true,
                self_closing: false,
                abort_after_nested: false,
                request_close_calls: 0,
                fallback_calls: 0,
                dispatched: Vec::new(),
            }
        }
    }

    impl WindowCommandHost for FakeCommandHost {
        fn drain_commands(&mut self) -> Vec<crate::WindowCommand> {
            self.batches.pop_front().unwrap_or_default()
        }

        fn request_close_mode(&self) -> RequestCloseDispatchMode {
            self.mode
        }

        fn is_self_closing(&self) -> bool {
            self.self_closing
        }

        fn dispatch_command(&mut self, cmd: crate::WindowCommand) -> CommandStepOutcome {
            match cmd {
                crate::WindowCommand::StartDrag => {
                    self.dispatched.push("start_drag");
                    CommandStepOutcome::NONE
                }
                crate::WindowCommand::Minimize => {
                    self.dispatched.push("minimize");
                    CommandStepOutcome::NONE
                }
                crate::WindowCommand::SetVisible(visible) => {
                    self.dispatched.push(if visible { "show" } else { "hide" });
                    if visible {
                        CommandStepOutcome {
                            explicit_visible: Some(true),
                            ..CommandStepOutcome::NONE
                        }
                    } else {
                        CommandStepOutcome::handled_close_or_hide(Some(false))
                    }
                }
                crate::WindowCommand::Close | crate::WindowCommand::ExitApp => {
                    self.dispatched.push("exit");
                    CommandStepOutcome::exit()
                }
                _ => CommandStepOutcome::NONE,
            }
        }

        fn begin_request_close(&mut self) -> RequestCloseActionResult {
            self.request_close_calls += 1;
            self.close_action
        }

        fn should_abort_after_nested(&self) -> bool {
            self.abort_after_nested
        }

        fn apply_fallback_close(&mut self) -> bool {
            self.fallback_calls += 1;
            self.self_closing = true;
            self.exit_now_on_fallback
        }
    }

    #[test]
    fn dispatch_window_commands_blocks_duplicate_and_reentrant_request_close() {
        let mut host = FakeCommandHost::new(
            vec![
                vec![
                    crate::WindowCommand::RequestClose,
                    crate::WindowCommand::RequestClose,
                    crate::WindowCommand::Minimize,
                ],
                // 嵌套回调中再次推入 RequestClose，必须被 allow_request_close = false 忽略。
                vec![
                    crate::WindowCommand::RequestClose,
                    crate::WindowCommand::SetVisible(false),
                ],
            ],
            RequestCloseDispatchMode::Immediate,
            RequestCloseActionResult::Dispatched {
                policy: crate::WindowClosePolicy::ExitOnLastWindow,
                stopped: false,
            },
        );

        let outcome = dispatch_window_commands(&mut host, true);
        assert_eq!(host.request_close_calls, 1);
        assert_eq!(host.fallback_calls, 0);
        assert!(!outcome.should_exit);
        assert!(outcome.handled_close_or_hide);
        assert_eq!(outcome.explicit_visible, Some(false));
        assert_eq!(host.dispatched, vec!["hide", "minimize"]);
    }

    #[test]
    fn dispatch_window_commands_applies_fallback_only_for_unhandled_non_custom() {
        // ExitOnLastWindow 且未 stop、未在嵌套中关闭/隐藏 -> 触发兜底退出。
        let mut exit_host = FakeCommandHost::new(
            vec![vec![crate::WindowCommand::RequestClose], vec![]],
            RequestCloseDispatchMode::Immediate,
            RequestCloseActionResult::Dispatched {
                policy: crate::WindowClosePolicy::ExitOnLastWindow,
                stopped: false,
            },
        );
        let exit_outcome = dispatch_window_commands(&mut exit_host, true);
        assert!(exit_outcome.should_exit);
        assert!(exit_outcome.handled_close_or_hide);
        assert_eq!(exit_host.fallback_calls, 1);

        // ExitOnLastWindow 但应用返回 Propagation::Stop -> 不触发兜底。
        let mut stopped_host = FakeCommandHost::new(
            vec![vec![crate::WindowCommand::RequestClose], vec![]],
            RequestCloseDispatchMode::Immediate,
            RequestCloseActionResult::Dispatched {
                policy: crate::WindowClosePolicy::ExitOnLastWindow,
                stopped: true,
            },
        );
        let stopped_outcome = dispatch_window_commands(&mut stopped_host, true);
        assert!(!stopped_outcome.should_exit);
        assert!(!stopped_outcome.handled_close_or_hide);
        assert_eq!(stopped_host.fallback_calls, 0);

        // Custom 策略下即使未 stop 且未处理关闭/隐藏，也不触发兜底。
        let mut custom_host = FakeCommandHost::new(
            vec![vec![crate::WindowCommand::RequestClose], vec![]],
            RequestCloseDispatchMode::Immediate,
            RequestCloseActionResult::Dispatched {
                policy: crate::WindowClosePolicy::Custom,
                stopped: false,
            },
        );
        let custom_outcome = dispatch_window_commands(&mut custom_host, true);
        assert!(!custom_outcome.should_exit);
        assert!(!custom_outcome.handled_close_or_hide);
        assert_eq!(custom_host.fallback_calls, 0);
    }

    #[test]
    fn dispatch_window_commands_hide_to_tray_and_deferred_mode() {
        // HideToTray 返回 handled_close_or_hide = true 且不退出。
        let mut tray_host = FakeCommandHost::new(
            vec![vec![
                crate::WindowCommand::RequestClose,
                crate::WindowCommand::RequestClose,
            ]],
            RequestCloseDispatchMode::Immediate,
            RequestCloseActionResult::HiddenToTray {
                explicit_visible: Some(false),
            },
        );
        let tray_outcome = dispatch_window_commands(&mut tray_host, true);
        assert_eq!(tray_host.request_close_calls, 1);
        assert!(!tray_outcome.should_exit);
        assert!(tray_outcome.handled_close_or_hide);
        assert_eq!(tray_outcome.explicit_visible, Some(false));

        // Deferred 模式仅在批次循环内登记一次 RequestClose，延后统一执行裁决与防重入嵌套排空。
        let mut deferred_host = FakeCommandHost::new(
            vec![
                vec![
                    crate::WindowCommand::StartDrag,
                    crate::WindowCommand::RequestClose,
                    crate::WindowCommand::RequestClose,
                    crate::WindowCommand::Minimize,
                ],
                vec![crate::WindowCommand::RequestClose],
            ],
            RequestCloseDispatchMode::Deferred,
            RequestCloseActionResult::Dispatched {
                policy: crate::WindowClosePolicy::ExitOnLastWindow,
                stopped: false,
            },
        );
        let mut deferred_outcome = dispatch_window_commands(&mut deferred_host, true);
        assert!(deferred_outcome.deferred_request_close);
        assert_eq!(deferred_host.request_close_calls, 0);
        assert_eq!(deferred_host.dispatched, vec!["start_drag", "minimize"]);
        assert!(run_request_close(&mut deferred_host, &mut deferred_outcome));
        assert_eq!(deferred_host.request_close_calls, 1);
        assert_eq!(deferred_host.fallback_calls, 1);
        assert!(deferred_outcome.should_exit);
        assert!(deferred_outcome.handled_close_or_hide);
    }

    #[test]
    fn dispatch_window_commands_respects_self_closing_and_exit_now_false() {
        let mut closing_host = FakeCommandHost::new(
            vec![vec![
                crate::WindowCommand::RequestClose,
                crate::WindowCommand::StartDrag,
            ]],
            RequestCloseDispatchMode::Immediate,
            RequestCloseActionResult::Exit { exit_now: true },
        );
        closing_host.self_closing = true;
        let closing_outcome = dispatch_window_commands(&mut closing_host, true);
        assert_eq!(closing_host.request_close_calls, 0);
        assert!(!closing_outcome.should_exit);
        assert_eq!(closing_host.dispatched, vec!["start_drag"]);

        // 多窗无头模式：Exit { exit_now: false } 仅标记 handled_close_or_hide 并继续排空后续命令。
        let mut multi_headless_host = FakeCommandHost::new(
            vec![vec![
                crate::WindowCommand::RequestClose,
                crate::WindowCommand::StartDrag,
            ]],
            RequestCloseDispatchMode::Immediate,
            RequestCloseActionResult::Exit { exit_now: false },
        );
        let mh_outcome = dispatch_window_commands(&mut multi_headless_host, true);
        assert_eq!(multi_headless_host.request_close_calls, 1);
        assert!(!mh_outcome.should_exit);
        assert!(mh_outcome.handled_close_or_hide);
        assert_eq!(multi_headless_host.dispatched, vec!["start_drag"]);

        // 嵌套排空后若宿主已标记 abort_after_nested，应短路且不触发 fallback close。
        let mut abort_host = FakeCommandHost::new(
            vec![
                vec![
                    crate::WindowCommand::RequestClose,
                    crate::WindowCommand::Minimize,
                ],
                vec![],
            ],
            RequestCloseDispatchMode::Immediate,
            RequestCloseActionResult::Dispatched {
                policy: crate::WindowClosePolicy::ExitOnLastWindow,
                stopped: false,
            },
        );
        abort_host.abort_after_nested = true;
        let abort_outcome = dispatch_window_commands(&mut abort_host, true);
        assert_eq!(abort_host.fallback_calls, 0);
        assert!(!abort_outcome.should_exit);
        assert!(abort_host.dispatched.is_empty());
    }

    struct FakeWindowHostDriver {
        runtimes: Vec<(AppRuntime<DummyApp>, String)>,
        attach_waker_calls: usize,
        urgent_wake: bool,
        runtime_wake_offset: Option<Duration>,
        extra_wake_offset: Option<Duration>,
        app_window_req: Option<unbound_platform::window::WindowConfig>,
        has_gpu_surface: bool,
        devtools_window_req: Option<unbound_platform::window::WindowConfig>,
        tray_prewarm_req: Option<unbound_platform::window::WindowConfig>,
        popup_syncs: Vec<(u64, unbound_platform::PopupWindowConfig)>,
        popup_closes: Vec<u64>,
        window_closes: Vec<unbound_platform::WindowId>,
        floating_syncs: Vec<(
            unbound_platform::WindowId,
            unbound_platform::FloatingLiveSync,
        )>,
        shield_syncs: Vec<(
            unbound_platform::WindowId,
            unbound_platform::PendingShieldLiveSync,
        )>,
        window_activations: Vec<unbound_platform::WindowId>,
    }

    impl FakeWindowHostDriver {
        fn new(runtime_count: usize) -> Self {
            let mut runtimes = Vec::with_capacity(runtime_count);
            for i in 0..runtime_count {
                runtimes.push((
                    AppRuntime::new(DummyApp, Vec2::new(800.0, 600.0)),
                    format!("win-{i}"),
                ));
            }
            Self {
                runtimes,
                attach_waker_calls: 0,
                urgent_wake: false,
                runtime_wake_offset: None,
                extra_wake_offset: None,
                app_window_req: None,
                has_gpu_surface: false,
                devtools_window_req: None,
                tray_prewarm_req: None,
                popup_syncs: Vec::new(),
                popup_closes: Vec::new(),
                window_closes: Vec::new(),
                floating_syncs: Vec::new(),
                shield_syncs: Vec::new(),
                window_activations: Vec::new(),
            }
        }
    }

    impl super::WindowHostDriver for FakeWindowHostDriver {
        type App = DummyApp;

        fn is_popup_window(&self, _window: &unbound_platform::NativeWindow) -> bool {
            false
        }

        fn is_prewarmed_tray_window(&self, _window_id: unbound_platform::WindowId) -> bool {
            false
        }

        fn resolve_devtools_host_runtime_mut(
            &mut self,
            _window_id: unbound_platform::WindowId,
        ) -> Option<(&mut AppRuntime<Self::App>, &str)> {
            None
        }

        fn resolve_host_runtime_mut(
            &mut self,
            _window_id: unbound_platform::WindowId,
        ) -> Option<(&mut AppRuntime<Self::App>, &str)> {
            let (rt, title) = self.runtimes.first_mut()?;
            Some((rt, title.as_str()))
        }

        fn on_attach_waker(&mut self, _waker: &Arc<dyn Fn() + Send + Sync>) {
            self.attach_waker_calls += 1;
        }

        fn for_each_runtime_mut(&mut self, mut f: impl FnMut(&mut AppRuntime<Self::App>)) {
            for (rt, _) in &mut self.runtimes {
                f(rt);
            }
        }

        fn has_urgent_wake(&self) -> bool {
            self.urgent_wake
        }

        fn next_runtime_wake_at(&self, now: std::time::Instant) -> Option<std::time::Instant> {
            self.runtime_wake_offset.map(|d| now + d)
        }

        fn extra_next_wake(&self, now: std::time::Instant) -> Option<std::time::Instant> {
            self.extra_wake_offset.map(|d| now + d)
        }

        fn take_pending_popup_syncs_slot(
            &mut self,
        ) -> Vec<(u64, unbound_platform::PopupWindowConfig)> {
            core::mem::take(&mut self.popup_syncs)
        }

        fn take_pending_popup_closes_slot(&mut self) -> Vec<u64> {
            core::mem::take(&mut self.popup_closes)
        }

        fn take_pending_app_window_request(
            &mut self,
        ) -> Option<unbound_platform::window::WindowConfig> {
            self.app_window_req.take()
        }

        fn has_gpu_surface_for_aux_windows(&self) -> bool {
            self.has_gpu_surface
        }

        fn take_pending_devtools_window_request(
            &mut self,
        ) -> Option<unbound_platform::window::WindowConfig> {
            self.devtools_window_req.take()
        }

        fn take_pending_tray_prewarm_request(
            &mut self,
        ) -> Option<unbound_platform::window::WindowConfig> {
            self.tray_prewarm_req.take()
        }

        fn take_pending_window_closes_slot(&mut self) -> Vec<unbound_platform::WindowId> {
            core::mem::take(&mut self.window_closes)
        }

        fn take_pending_floating_syncs_slot(
            &mut self,
        ) -> Vec<(
            unbound_platform::WindowId,
            unbound_platform::FloatingLiveSync,
        )> {
            core::mem::take(&mut self.floating_syncs)
        }

        fn take_pending_shield_syncs_slot(
            &mut self,
        ) -> Vec<(
            unbound_platform::WindowId,
            unbound_platform::PendingShieldLiveSync,
        )> {
            core::mem::take(&mut self.shield_syncs)
        }

        fn take_pending_window_activations_slot(&mut self) -> Vec<unbound_platform::WindowId> {
            core::mem::take(&mut self.window_activations)
        }

        fn handle_host_event(
            &mut self,
            _state: &mut unbound_platform::window::PlatformState,
            _window: &unbound_platform::NativeWindow,
            _event: unbound_platform::window::PlatformEvent,
        ) -> unbound_platform::backend::Flow {
            unbound_platform::backend::Flow::Continue
        }

        fn handle_host_frame(
            &mut self,
            _state: &mut unbound_platform::window::PlatformState,
            _window: &unbound_platform::NativeWindow,
        ) -> unbound_platform::backend::Flow {
            unbound_platform::backend::Flow::Continue
        }
    }

    #[test]
    fn window_host_driver_next_wake_honors_urgency_and_min_deadline() {
        let mut driver = FakeWindowHostDriver::new(1);
        assert!(super::drive_next_wake(&driver).is_none());

        // 仅运行期唤醒存在时返回对应偏移量。
        driver.runtime_wake_offset = Some(Duration::from_millis(80));
        let before = std::time::Instant::now();
        let wake_rt = super::drive_next_wake(&driver);
        assert!(wake_rt.is_some_and(|t| t >= before + Duration::from_millis(70)));

        // 附加唤醒（如多窗空闲回收）更早时应取较早者。
        driver.extra_wake_offset = Some(Duration::from_millis(15));
        let before_min = std::time::Instant::now();
        let wake_min = super::drive_next_wake(&driver);
        assert!(wake_min.is_some_and(|t| t <= before_min + Duration::from_millis(50)));

        // ADR-0146 高优先级内容护盾或延迟复显/隐藏时应立即唤醒。
        driver.urgent_wake = true;
        let before_urgent = std::time::Instant::now();
        let wake_urgent = super::drive_next_wake(&driver);
        assert!(
            wake_urgent.is_some_and(
                |t| t >= before_urgent && t <= before_urgent + Duration::from_millis(10)
            )
        );
    }

    #[test]
    fn window_host_driver_take_window_request_enforces_priority_and_gpu_gate() {
        let mut driver = FakeWindowHostDriver::new(1);
        driver.app_window_req =
            Some(unbound_platform::window::WindowConfig::default().with_title("app"));
        driver.devtools_window_req =
            Some(unbound_platform::window::WindowConfig::default().with_title("devtools"));
        driver.tray_prewarm_req =
            Some(unbound_platform::window::WindowConfig::default().with_title("tray"));

        // 无 GPU 表面时仍允许消费显式应用子窗口请求，但阻止辅助窗口（DevTools/托盘）。
        assert_eq!(
            super::drive_take_window_request(&mut driver).map(|c| c.title),
            Some("app".to_string())
        );
        assert!(super::drive_take_window_request(&mut driver).is_none());

        // 就绪 GPU 表面后按 DevTools -> 托盘预热顺序消费。
        driver.has_gpu_surface = true;
        assert_eq!(
            super::drive_take_window_request(&mut driver).map(|c| c.title),
            Some("devtools".to_string())
        );
        assert_eq!(
            super::drive_take_window_request(&mut driver).map(|c| c.title),
            Some("tray".to_string())
        );
        assert!(super::drive_take_window_request(&mut driver).is_none());
    }

    #[test]
    fn window_host_driver_attach_waker_and_queue_drains() {
        let mut driver = FakeWindowHostDriver::new(2);
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&hits);
        let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            hits_clone.fetch_add(1, Ordering::Relaxed);
        });
        super::drive_attach_waker(&mut driver, waker);
        assert_eq!(driver.attach_waker_calls, 1);

        driver.popup_closes = vec![1, 2];
        driver.window_closes = vec![unbound_platform::WindowId(10)];
        driver.window_activations = vec![unbound_platform::WindowId(20)];
        assert_eq!(
            super::drive_take_popup_close_requests(&mut driver),
            vec![1, 2]
        );
        assert!(super::drive_take_popup_close_requests(&mut driver).is_empty());
        assert_eq!(
            super::drive_take_window_close_requests(&mut driver),
            vec![unbound_platform::WindowId(10)]
        );
        assert_eq!(
            super::drive_take_pending_window_activations(&mut driver),
            vec![unbound_platform::WindowId(20)]
        );
        assert!(super::drive_take_popup_sync_requests(&mut driver).is_empty());
        assert!(super::drive_take_pending_floating_syncs(&mut driver).is_empty());
        assert!(super::drive_take_pending_shield_syncs(&mut driver).is_empty());
    }
}
