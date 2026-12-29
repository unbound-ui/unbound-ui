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

pub(crate) fn translate_modifiers(m: Modifiers) -> AppModifiers {
    AppModifiers {
        shift: m.shift,
        ctrl: m.control,
        alt: m.alt,
        meta: m.meta,
    }
}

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

pub(crate) fn sync_os_scale(os_scale: &mut f32, window: &NativeWindow) -> f32 {
    let raw = window.scale_factor() as f32;
    if raw.is_finite() && raw > 0.0 {
        *os_scale = raw.clamp(0.5, 4.0);
    }
    *os_scale
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VulkanWaitStrategy {
    DeviceWaitIdle,
    PerWindowFenceAndFreeAtlases,
}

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
                self.runtime.invalidate_paint();
            } else {
                self.runtime.invalidate();
            }
            window.request_redraw();
        }
    }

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
                    renderer.gpu.wait_idle();
                }
                VulkanWaitStrategy::PerWindowFenceAndFreeAtlases => {
                    renderer.wait_all_in_flight_fences();
                    renderer.gpu.wait_graphics_queue_idle();
                }
            }
            if let Some(mut swapchain) = swapchain {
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
                atlases.free();
            }
            renderer.destroy();
        }
    }
}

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

#[must_use]
pub(crate) const fn is_dark_window_icon_theme(theme: ThemeKind) -> bool {
    matches!(theme, ThemeKind::Dark | ThemeKind::HighContrast)
}

pub(crate) struct WindowAppearanceHost<'a> {
    pub(crate) appearance: &'a mut WindowAppearance,
    pub(crate) renderer: &'a mut Option<Renderer>,
    pub(crate) surface_alpha: &'a mut SurfaceAlpha,
    pub(crate) swapchain_dirty: &'a mut bool,
    pub(crate) app_icon: Option<&'a crate::icon::AppIcon>,
    pub(crate) applied_icon_dark: &'a mut Option<bool>,
}

pub(crate) fn sync_runtime_appearance_ledger<A: Application>(
    appearance: &mut WindowAppearance,
    runtime: &AppRuntime<A>,
    caps: AppearanceCaps,
    theme: ThemeKind,
) -> AppearanceDiff {
    let intent = runtime.backdrop_intent();
    appearance.set_host_clear_alpha(runtime.clear_alpha());
    appearance.set_backdrop_strength(runtime.backdrop_strength());
    appearance.set_window_active(runtime.window_active());
    appearance.set_force_active_appearance(runtime.force_active_appearance());
    appearance.set_intent(intent, caps, theme)
}

impl WindowAppearanceHost<'_> {
    pub(crate) fn apply_appearance_diff(&mut self, window: &NativeWindow, diff: AppearanceDiff) {
        crate::appearance::apply_appearance_diff_to_window(&diff, window);
        if let (Some(clear_alpha), Some(renderer)) = (diff.clear_alpha, self.renderer.as_mut()) {
            renderer.set_clear_alpha(clear_alpha);
        }
    }

    pub(crate) fn sync_appearance<A: Application>(
        &mut self,
        runtime: &AppRuntime<A>,
        theme_driver: &ThemeTransitionDriver,
        window: &NativeWindow,
    ) {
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
        let theme = theme_driver.effective_backdrop_theme();
        let diff = sync_runtime_appearance_ledger(self.appearance, runtime, caps, theme);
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ContentShieldActiveOutcome {
    pub(crate) cloaked_inactive_or_obscured: bool,
    pub(crate) touched_shield: bool,
}

impl<A: Application> WindowThrottleLifecycle<'_, A> {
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
    #[must_use]
    pub(crate) fn has_high_priority_redraw_channel(&self) -> bool {
        self.content_shield.requires_high_priority_redraw()
            || self.deferred_reveal.is_shield_protected()
            || self.deferred_hide.is_pending()
    }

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
            touched_shield = was_active || iconic_was_enabled;
        } else if was_active || iconic_was_enabled {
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
                    state.pacer.request_immediate(now);
                    if let Some(pacer) = local_pacer {
                        pacer.request_immediate(now);
                    }
                    window.request_redraw();
                    return None;
                }
                crate::ShieldRevealFallbackOutcome::SubmitClearColorThenUncloak => {
                    if !clear_color_fallback() && !unrecoverable_error {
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommandStepOutcome {
    pub(crate) exit: bool,
    pub(crate) handled_close_or_hide: bool,
    pub(crate) explicit_visible: Option<bool>,
    pub(crate) stop_draining: bool,
}

impl CommandStepOutcome {
    pub(crate) const NONE: Self = Self {
        exit: false,
        handled_close_or_hide: false,
        explicit_visible: None,
        stop_draining: false,
    };

    pub(crate) const fn exit() -> Self {
        Self {
            exit: true,
            handled_close_or_hide: true,
            explicit_visible: None,
            stop_draining: true,
        }
    }

    pub(crate) const fn handled_close_or_hide(explicit_visible: Option<bool>) -> Self {
        Self {
            exit: false,
            handled_close_or_hide: true,
            explicit_visible,
            stop_draining: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RequestCloseDispatchMode {
    Immediate,
    Deferred,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommandDispatchOutcome {
    pub(crate) should_exit: bool,
    pub(crate) explicit_visible: Option<bool>,
    pub(crate) handled_close_or_hide: bool,
    pub(crate) deferred_request_close: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RequestCloseActionResult {
    HiddenToTray {
        explicit_visible: Option<bool>,
    },
    Exit {
        exit_now: bool,
    },
    Dispatched {
        policy: crate::WindowClosePolicy,
        stopped: bool,
    },
    Skipped,
}

pub(crate) trait WindowCommandHost {
    fn drain_commands(&mut self) -> Vec<crate::WindowCommand>;

    fn request_close_mode(&self) -> RequestCloseDispatchMode {
        RequestCloseDispatchMode::Immediate
    }

    fn is_self_closing(&self) -> bool {
        false
    }

    fn dispatch_command(&mut self, cmd: crate::WindowCommand) -> CommandStepOutcome;

    fn begin_request_close(&mut self) -> RequestCloseActionResult;

    fn drain_nested_commands(&mut self) -> CommandDispatchOutcome
    where
        Self: Sized,
    {
        dispatch_window_commands(self, false)
    }

    fn should_abort_after_nested(&self) -> bool {
        false
    }

    fn should_fallback_close(
        &self,
        policy: crate::WindowClosePolicy,
        stopped: bool,
        nested_handled_close_or_hide: bool,
    ) -> bool {
        policy != crate::WindowClosePolicy::Custom && !stopped && !nested_handled_close_or_hide
    }

    fn apply_fallback_close(&mut self) -> bool;
}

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

pub(crate) trait WindowHostDriver {
    type App: Application;

    fn is_popup_window(&self, window: &NativeWindow) -> bool;

    fn is_prewarmed_tray_window(&self, window_id: WindowId) -> bool;

    fn resolve_devtools_host_runtime_mut(
        &mut self,
        window_id: WindowId,
    ) -> Option<(&mut AppRuntime<Self::App>, &str)>;

    fn resolve_host_runtime_mut(
        &mut self,
        window_id: WindowId,
    ) -> Option<(&mut AppRuntime<Self::App>, &str)>;

    fn on_attach_waker(&mut self, waker: &Arc<dyn Fn() + Send + Sync>);

    fn for_each_runtime_mut(&mut self, f: impl FnMut(&mut AppRuntime<Self::App>));

    fn has_urgent_wake(&self) -> bool;

    fn next_runtime_wake_at(&self, now: Instant) -> Option<Instant>;

    fn extra_next_wake(&self, _now: Instant) -> Option<Instant> {
        None
    }

    fn take_pending_popup_syncs_slot(&mut self) -> Vec<(u64, PopupWindowConfig)>;

    fn take_pending_popup_closes_slot(&mut self) -> Vec<u64>;

    fn take_pending_app_window_request(&mut self) -> Option<WindowConfig> {
        None
    }

    fn has_gpu_surface_for_aux_windows(&self) -> bool;

    fn take_pending_devtools_window_request(&mut self) -> Option<WindowConfig>;

    fn take_pending_theme_editor_window_request(&mut self) -> Option<WindowConfig> {
        None
    }

    fn take_pending_tray_prewarm_request(&mut self) -> Option<WindowConfig>;

    fn take_pending_window_closes_slot(&mut self) -> Vec<WindowId>;

    fn take_pending_floating_syncs_slot(&mut self) -> Vec<(WindowId, FloatingLiveSync)>;

    fn take_pending_shield_syncs_slot(&mut self) -> Vec<(WindowId, PendingShieldLiveSync)> {
        Vec::new()
    }

    fn take_pending_window_activations_slot(&mut self) -> Vec<WindowId> {
        Vec::new()
    }

    fn before_event_or_frame(&mut self, _now: Instant) {}

    fn handle_host_event(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        event: PlatformEvent,
    ) -> Flow;

    fn handle_host_frame(&mut self, state: &mut PlatformState, window: &NativeWindow) -> Flow;
}

pub(crate) fn drive_accessibility_update_for_window<D: WindowHostDriver>(
    driver: &mut D,
    window: &NativeWindow,
) -> Option<accesskit::TreeUpdate> {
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

pub(crate) fn drive_take_popup_sync_requests<D: WindowHostDriver>(
    driver: &mut D,
) -> Vec<(u64, PopupWindowConfig)> {
    driver.take_pending_popup_syncs_slot()
}

pub(crate) fn drive_take_popup_close_requests<D: WindowHostDriver>(driver: &mut D) -> Vec<u64> {
    driver.take_pending_popup_closes_slot()
}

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
    if let Some(theme_editor_window) = driver.take_pending_theme_editor_window_request() {
        return Some(theme_editor_window);
    }
    driver.take_pending_tray_prewarm_request()
}

pub(crate) fn drive_take_window_close_requests<D: WindowHostDriver>(
    driver: &mut D,
) -> Vec<WindowId> {
    driver.take_pending_window_closes_slot()
}

pub(crate) fn drive_take_pending_floating_syncs<D: WindowHostDriver>(
    driver: &mut D,
) -> Vec<(WindowId, FloatingLiveSync)> {
    driver.take_pending_floating_syncs_slot()
}

pub(crate) fn drive_take_pending_shield_syncs<D: WindowHostDriver>(
    driver: &mut D,
) -> Vec<(WindowId, PendingShieldLiveSync)> {
    driver.take_pending_shield_syncs_slot()
}

pub(crate) fn drive_take_pending_window_activations<D: WindowHostDriver>(
    driver: &mut D,
) -> Vec<WindowId> {
    driver.take_pending_window_activations_slot()
}

pub(crate) fn drive_event<D: WindowHostDriver>(
    driver: &mut D,
    state: &mut PlatformState,
    window: &NativeWindow,
    event: PlatformEvent,
) -> Flow {
    driver.before_event_or_frame(Instant::now());
    driver.handle_host_event(state, window, event)
}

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
        assert_eq!(
            resolve_effective_composite_alpha(SurfaceAlpha::PreMultiplied, true, true),
            CompositeAlphaMode::Opaque
        );
        assert_eq!(
            resolve_effective_composite_alpha(SurfaceAlpha::PreMultiplied, false, true),
            CompositeAlphaMode::Opaque
        );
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
        assert!((resolve_frame_anim_dt(2.5, false) - frame_cap).abs() < f32::EPSILON);
        assert!((resolve_frame_anim_dt(0.1, false) - frame_cap).abs() < f32::EPSILON);
        assert!((resolve_frame_anim_dt(frame_cap, false) - frame_cap).abs() < f32::EPSILON);

        let sub_frame = resolve_frame_anim_dt(0.008, false);
        assert!((sub_frame - 0.008).abs() < f32::EPSILON);
        assert!(sub_frame > 0.0 && sub_frame < frame_cap);

        assert_eq!(resolve_frame_anim_dt(0.0, false), 0.0);
    }

    #[test]
    fn resolve_frame_anim_dt_preserves_and_caps_continuous_animation() {
        use super::resolve_frame_anim_dt;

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

        assert!(
            !lifecycle.has_high_priority_redraw_channel(),
            "SessionLocked dormant state must not enable high-priority busy redraw"
        );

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

        assert!(!lifecycle.apply_minimized_event(&mut pacer, true, None));
        assert!(pacer.is_minimized());
        assert!(lifecycle.content_shield.is_cloaked());
        assert!(
            lifecycle
                .content_shield
                .needs_clean_present_before_uncloak()
        );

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

        driver.runtime_wake_offset = Some(Duration::from_millis(80));
        let before = std::time::Instant::now();
        let wake_rt = super::drive_next_wake(&driver);
        assert!(wake_rt.is_some_and(|t| t >= before + Duration::from_millis(70)));

        driver.extra_wake_offset = Some(Duration::from_millis(15));
        let before_min = std::time::Instant::now();
        let wake_min = super::drive_next_wake(&driver);
        assert!(wake_min.is_some_and(|t| t <= before_min + Duration::from_millis(50)));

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

        assert_eq!(
            super::drive_take_window_request(&mut driver).map(|c| c.title),
            Some("app".to_string())
        );
        assert!(super::drive_take_window_request(&mut driver).is_none());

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

    #[test]
    fn sync_runtime_appearance_ledger_propagates_force_active_appearance_lock() {
        struct DummyApp;
        impl crate::Application for DummyApp {
            type State = ();
            fn init(&mut self, _ctx: &mut crate::AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: crate::AppEvent,
                _ctx: &mut crate::AppContext,
            ) -> crate::EventOutcome {
                crate::EventOutcome::default()
            }
            fn view(&mut self, _state: &Self::State, _view: &mut crate::ViewBuilder<'_>) {}
        }

        let mut runtime = crate::AppRuntime::new(DummyApp, unbound_math::Vec2::new(800.0, 600.0));
        runtime.set_backdrop_intent(crate::appearance::AppearanceIntent::AccentTint(0xCC1E_1E1E));
        let caps = crate::appearance::AppearanceCaps::new(Some(22621), true, true);
        let mut appearance = crate::appearance::WindowAppearance::new();

        assert!(!runtime.force_active_appearance());
        assert!(runtime.window_active());
        assert!(runtime.effective_window_active());

        let _ = super::sync_runtime_appearance_ledger(
            &mut appearance,
            &runtime,
            caps,
            unbound_theme::ThemeKind::Dark,
        );
        assert!((appearance.applied_clear_alpha() - 0.0).abs() < 1e-6);

        let lock_flags = runtime.set_force_active_appearance(true);
        assert_eq!(lock_flags, crate::DirtyFlags::CHROME_PAINT);
        assert!(!lock_flags.needs_layout());
        assert!(!lock_flags.needs_rebuild());
        assert_eq!(
            runtime.set_force_active_appearance(true),
            crate::DirtyFlags::NONE
        );

        let _ = runtime.set_window_active(false);
        let _ = runtime.set_window_focused(false);
        assert!(!runtime.window_active());
        assert!(!runtime.context().window_focused);
        assert!(runtime.effective_window_active());

        let _ = super::sync_runtime_appearance_ledger(
            &mut appearance,
            &runtime,
            caps,
            unbound_theme::ThemeKind::Dark,
        );
        assert!(appearance.force_active_appearance());
        assert!(!appearance.window_active());
        assert!(appearance.effective_window_active());
        assert!((appearance.applied_clear_alpha() - 0.0).abs() < 1e-6);

        let unlock_flags = runtime.set_force_active_appearance(false);
        assert_eq!(unlock_flags, crate::DirtyFlags::CHROME_PAINT);
        assert!(!runtime.effective_window_active());
        assert!(runtime.has_pending_dirty());

        let _ = super::sync_runtime_appearance_ledger(
            &mut appearance,
            &runtime,
            caps,
            unbound_theme::ThemeKind::Dark,
        );
        assert!(!appearance.force_active_appearance());
        assert!(!appearance.effective_window_active());
        assert!((appearance.applied_clear_alpha() - 1.0).abs() < 1e-6);

        let _ = runtime.set_force_active_appearance(true);
        let self_drawn_caps = crate::appearance::AppearanceCaps::new(Some(19045), true, false);
        runtime.set_backdrop_intent(crate::appearance::AppearanceIntent::Material(Some(
            unbound_platform::WindowBackdropMaterial::Mica,
        )));
        let mut self_drawn_appearance = crate::appearance::WindowAppearance::new();
        let _ = super::sync_runtime_appearance_ledger(
            &mut self_drawn_appearance,
            &runtime,
            self_drawn_caps,
            unbound_theme::ThemeKind::Dark,
        );
        assert!(self_drawn_appearance.self_drawn_opacity() > 0.0);

        let _ = runtime.set_force_active_appearance(false);
        let _ = super::sync_runtime_appearance_ledger(
            &mut self_drawn_appearance,
            &runtime,
            self_drawn_caps,
            unbound_theme::ThemeKind::Dark,
        );
        assert_eq!(self_drawn_appearance.self_drawn_opacity(), 0.0);
    }
}
