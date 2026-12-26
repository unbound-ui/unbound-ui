//! 多窗口共享 `VkDevice` 协调器运行时。
//!
//! 使同一进程内的主窗口与多个辅助窗口共享单一底层 [`Arc<Gpu>`] 设备与共享基础图集
//! [`Arc<AtlasSet>`]，同时为每个窗口维持独立的 [`AppRuntime`]、[`Surface`]、[`Swapchain`]、
//! [`Renderer`]、[`FramePacer`] 与事件路由。

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

use rustc_hash::FxHashMap;
use unbound_asset::{AssetId, AtlasPageId};
use unbound_gpu::atlas::AtlasSet;
use unbound_gpu::debug::{RecoveryPolicy, is_device_lost, recover_with};
use unbound_gpu::device::{
    Gpu, GpuConfig, RTSS_VULKAN_LAYER_MODULE, detect_rtss_vulkan_layer_loaded,
    last_init_diagnostics,
};
use unbound_gpu::surface::{AcquireOutcome, PresentOutcome, Surface, Swapchain};
use unbound_gpu::swapchain::{CompositeAlphaMode, PresentConfig};
use unbound_gpu::{Camera, Renderer};
use unbound_input::PointerButton;
use unbound_math::Vec2;
use unbound_platform::backend::{Flow, PlatformApp, PlatformWindow};
use unbound_platform::win32_frame::{FrameHitMetrics, WindowBackdropMaterial};
use unbound_platform::window::{
    ButtonState, ImeEvent, Modifiers, MouseButton, PlatformError, PlatformEvent, PlatformState,
    ScreenRect, SurfaceAlpha, SystemSessionEvent, WindowConfig, WindowPosition,
};
use unbound_platform::{
    ExternalDragFeedback, FloatingPlacementStrategy, FloatingWindowCapabilities,
    FloatingWindowPolicy, FramePacer, InboundDragEvent, InboundDragPhase, MonitorWorkArea,
    NativePlatformDragProbe, NativeWindow, OutboundDragModalDriver, OutboundDragRequest,
    OutboundFileDragOutcome, PlatformDragPayload, PlatformDragProbe, PlatformFileDropEvent,
    PopupHostRegistry, PopupWindowConfig, RelativeMonitorAnchor, WindowId, WindowRegistry,
    WindowRole, WindowSlot, ZOrderHitTarget, ZOrderProbeFilter, begin_outbound_drag_with_driver,
    clamp_rect_to_work_area, resolve_floating_placement, screen_physical_to_client_logical,
    solve_edge_snap, virtual_desktop_hit_to_client_logical,
};
use unbound_theme::ThemeSet;
use unbound_widgets::context_menu::ContextMenuState;

use crate::appearance::WindowAppearance;
#[cfg(feature = "control-plane")]
use crate::control_plane::{
    ControlBridgeHandle, ControlCommandSpec, ControlPlaneConfig, ControlPlaneGateway,
    ExtensionCallback, GatewayExtensionCallback, WindowSummary,
};
use crate::floating_host::FloatingHost;
use crate::theme_driver::{ThemeSnapshotKey, ThemeTransitionDriver, make_theme_snapshot_key};
use crate::tray_menu_host::{TrayCustomMenuHost, TrayCustomMenuPresentResult};
use crate::window_host_core::{
    ExternalGpuSlotMap, SignalWaker, VulkanWaitStrategy, WindowAppearanceHost, WindowGpuOpsContext,
    WindowHostDriver, WindowThrottleLifecycle, dispatch_platform_key_input,
    drive_accessibility_action, drive_accessibility_update_for_window, drive_attach_waker,
    drive_event, drive_frame, drive_next_wake, drive_take_pending_floating_syncs,
    drive_take_pending_shield_syncs, drive_take_pending_window_activations,
    drive_take_popup_close_requests, drive_take_popup_sync_requests,
    drive_take_window_close_requests, drive_take_window_request, register_all_viewport_passes,
    register_viewport_pass_factory, resolve_composite_alpha, resolve_frame_anim_dt,
    resolve_initial_backdrop_extension, sync_os_scale, translate_app_key, translate_modifiers,
    translate_pointer_button, translate_tray_context_key, window_instance_extensions,
};
use crate::window_runner::TrayMenuWindowSurface;
use crate::{
    AppKey, AppRuntime, Application, Bc7GpuOp, DirtyFlags, ExternalTextureOp, ImeUpdate,
    ManagedExternalTextureOp, TileAtlasOp, VideoSurfaceOp, WindowCommand,
};
use unbound_theme::ThemeKind;

pub use unbound_platform::window::{GhostPurpose, WindowLaunchToken};

/// 辅助窗口的获取与复用策略。
///
/// 默认采用按需创建（[`WindowAcquireStrategy::OnDemand`]），
/// 并预留 [`WindowAcquireStrategy::Pooled`] 扩展变体以便后续演进为隐藏窗口对象池。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WindowAcquireStrategy {
    /// 每次打开辅助窗口时按需创建原生窗口与渲染资源，关闭时销毁。
    #[default]
    OnDemand,
    /// 预留扩展：从可复用窗口池借出与归还隐藏辅助窗口。
    Pooled,
}

/// 为新打开的窗口构造对应 [`Application`] 实例的工厂契约。
pub trait MultiWindowFactory<A: Application> {
    /// 当协调器打开或注册编号为 `id` 的窗口时，根据其配置构造应用实例。
    fn create(&mut self, id: WindowId, config: &WindowConfig) -> A;

    /// 可选：按单窗粒度返回该窗口的显式宿主能力覆写。
    ///
    /// 返回 `None` 时沿用请求显式绑定的能力或协调器主窗能力（支持混合拓扑，例如
    /// `BareSurface` 主窗 + `DesktopApp` 次窗/独立调试窗）。
    fn host_capabilities(
        &self,
        _id: WindowId,
        _config: &WindowConfig,
    ) -> Option<crate::host_capabilities::HostCapabilities> {
        None
    }
}

impl<A, F> MultiWindowFactory<A> for F
where
    A: Application,
    F: FnMut(WindowId, &WindowConfig) -> A,
{
    fn create(&mut self, id: WindowId, config: &WindowConfig) -> A {
        self(id, config)
    }
}

fn platform_window_id(window: &NativeWindow) -> WindowId {
    WindowId(window.id().0 as u64)
}

/// 判断交换链重建返回的真实范围是否滞后于当前窗口客户区尺寸（如最小化还原过渡帧）。
#[must_use]
pub(crate) const fn should_retry_swapchain_after_recreate(
    requested: (u32, u32),
    actual: (u32, u32),
) -> bool {
    actual.0 == 0 || actual.1 == 0 || actual.0 != requested.0 || actual.1 != requested.1
}

/// 将平台层拖拽缩放不动边锚点映射为 GPU 交换链呈现重力。
///
/// 拖拽左/上边缘缩放时需固定右/下不动边（`Max`），空闲或拖拽右/下边缘时保持默认的左上锚定（`Min`）。
#[must_use]
pub(crate) const fn resize_anchor_to_present_gravity(
    anchor: unbound_platform::ResizeAnchor,
) -> unbound_gpu::PresentGravity {
    let x = if anchor.align_right {
        unbound_gpu::PresentGravityAxis::Max
    } else {
        unbound_gpu::PresentGravityAxis::Min
    };
    let y = if anchor.align_bottom {
        unbound_gpu::PresentGravityAxis::Max
    } else {
        unbound_gpu::PresentGravityAxis::Min
    };
    unbound_gpu::PresentGravity::new(x, y)
}

/// 构造携带合成方式与当前拖拽缩放呈现重力的交换链 [`PresentConfig`]。
///
/// `WM_EXITSIZEMOVE` 清零锚点后不得单独触发多余的 `Swapchain::recreate()`，
/// 新重力会在下次尺寸变更创建/重建交换链时自动生效。
#[must_use]
pub(crate) fn build_present_config(
    enabled_device_extensions: &[String],
    sync_mode: unbound_gpu::PresentSyncMode,
    composite_alpha: CompositeAlphaMode,
    resize_anchor: unbound_platform::ResizeAnchor,
) -> PresentConfig {
    PresentConfig::from_sync_mode(enabled_device_extensions, sync_mode)
        .with_composite_alpha(composite_alpha)
        .with_present_gravity(resize_anchor_to_present_gravity(resize_anchor))
}

/// 单个窗口的独立运行时与渲染上下文。
///
/// 底层 [`Gpu`] 与 [`AtlasSet`] 由 [`MultiWindowCoordinator`] 统一共享，
/// 本结构体仅持有逐窗口独立的 [`AppRuntime`]、[`Surface`]、
/// [`Swapchain`] 与 [`Renderer`] 与轻量帧节拍配置/可见性镜像；真实 [`FramePacer`] 实例由平台层
/// `PlatformState::pacer` 作为单一真相源持有。
pub struct WindowContext<A: Application> {
    /// 窗口独立的应用运行时。
    pub runtime: AppRuntime<A>,
    /// 窗口帧率与节流配置（建窗前暂存配置，建窗后与平台 `state.pacer` 保持镜像）。
    frame_pacing_config: unbound_platform::FramePacingConfig,
    /// 窗口可见性镜像（用于无平台句柄时的挂起判定与跨窗显隐向 `state.pacer` 落地）。
    pacer_visible: bool,
    /// 窗口最小化态镜像（用于无平台句柄时的挂起判定）。
    pacer_minimized: bool,
    /// 窗口遮挡态镜像（用于无平台句柄时的挂起判定）。
    pacer_occluded: bool,
    /// 窗口前台聚焦态镜像（用于跨窗激活与建窗初始化向 `state.pacer` 落地）。
    pacer_focused: bool,
    /// 是否存在尚未同步到平台 `state.pacer` 的配置或显隐/挂起状态（含首次建窗初始化）。
    pacer_state_dirty: bool,
    /// 跨窗操作请求的待落地即时唤醒标记。
    pacer_pending_immediate: bool,
    /// 跨窗操作请求的待落地常规帧唤醒标记。
    pacer_pending_frame: bool,
    /// 跨窗操作记录的待落地活跃信号标记。
    pacer_pending_activity: bool,
    /// 共享设备上的逐窗口渲染器。
    renderer: Option<Renderer>,
    /// 逐窗口 Vulkan 表面。
    surface: Option<Surface>,
    /// 逐窗口交换链。
    swapchain: Option<Swapchain>,
    /// 可跨交换链重建稳定持有的 Win32 DirectComposition visual 控制器。
    dcomp_controller: Option<Arc<unbound_gpu::Win32DCompVisualController>>,
    /// 窗口创建配置快照。
    pub config: WindowConfig,
    pointer: Vec2,
    modifiers: Modifiers,
    last_frame: Instant,
    swapchain_dirty: bool,
    committed_request: (u32, u32),
    surface_alpha: SurfaceAlpha,
    scene_generation: u64,
    frame_dropped: bool,
    os_scale: f32,
    frame_metrics: Option<Arc<FrameHitMetrics>>,
    /// 本窗口的主题过渡驱动器（多可见窗口共享协调器时间戳同步推进）。
    theme_driver: ThemeTransitionDriver,
    appearance: WindowAppearance,
    /// 本窗口的实时动效背景单调时钟（用于计算平滑相位与失焦降速）。
    live_motion_clock: unbound_widgets::LiveMotionClock,
    /// 实时动效单调纪元基准时间。
    live_motion_epoch: Instant,
    external_gpu_slots: ExternalGpuSlotMap,
    bound_snapshots:
        FxHashMap<crate::ExternalTextureHandle, Arc<unbound_gpu::SharedSnapshotTexture>>,
    blur_tracker: unbound_gpu::TextureBlurSlotTracker,
    bc7_fallback_pages: FxHashMap<AtlasPageId, (u32, Vec<u8>)>,
    bc7_fallback_standalone: FxHashMap<AssetId, u32>,
    popup_host: PopupHostRegistry,
    screen_origin: (i32, i32),
    outer_bounds: ScreenRect,
    normal_bounds: Option<ScreenRect>,
    /// 运行时生效的最小逻辑尺寸约束（`(0, 0)` 表示无最小限制）。
    min_size: (u32, u32),
    /// 运行时生效的最大逻辑尺寸约束（`None` 表示对应轴无最大限制）。
    max_size: (Option<u32>, Option<u32>),
    was_suspended: bool,
    /// 零窗后台常驻与托盘休眠状态机（跟踪当前窗口可见性与 `HideToTray` 恢复意图）。
    residency: crate::WindowResidencyState,
    /// 当前窗口绑定的浅/深双态应用图标（`BareSurface` 未显式提供时为 `None`，不注入框架默认图标）。
    app_icon: Option<crate::icon::AppIcon>,
    /// 最近一次已应用到原生窗口的图标深浅态（避免每帧重复下发 `WM_SETICON`）。
    applied_icon_dark: Option<bool>,
    /// 启动画面浅色大图标已上传的外部 Bindless 纹理槽位。
    splash_icon_light_slot: Option<u32>,
    /// 启动画面深色大图标已上传的外部 Bindless 纹理槽位。
    splash_icon_dark_slot: Option<u32>,
    /// 单窗口同宿启动画面状态机（仅启用启动画面的主窗口持有）。
    splash: Option<crate::splash::SplashController>,
    /// 启动画面外部就绪句柄（未提供时首帧自动进入最短驻留与淡出流程）。
    startup_handle: Option<crate::splash::StartupHandle>,
    /// 零白屏首帧保护：首帧提交完成后再显示主窗口。
    deferred_show_on_first_frame: bool,
    /// 隐藏态复显保护：从隐藏态恢复可见时先渲染并提交一帧新画面，再显式显示与按需激活窗口。
    deferred_reveal: crate::DeferredRevealState,
    /// 净帧隐藏保护（`HideAfterCleanPresent` / `MinimizeAfterCleanPresent`）：先提交一帧干净画面，再隐藏或最小化窗口并休眠。
    deferred_hide: crate::DeferredHideState,
    /// 通用窗口内容护盾状态机（业务中立：策略、激活态、多缓冲清零与 Cloak-Before-Reveal 门控）。
    content_shield: crate::WindowContentShieldState,
    /// 是否已完成至少一次交换链呈现。
    first_frame_presented: bool,
    /// 软光栅窗口在本次可见周期内是否已完成首次 DWM 重定向表面提交。
    software_surface_committed: bool,
    /// 已注册的 3D 视口自定义渲染通道工厂集合。
    viewport_pass_factories: Vec<crate::window_host_core::RegisteredViewportPassFactory>,
    /// 缓存最近一次同步到原生窗口的 IME 允许状态，仅在变化时下发平台调用。
    ime_allowed: Option<bool>,
    /// 缓存最近一次同步到原生窗口的 IME 物理光标区，用于去重与仲裁显式覆盖。
    ime_cursor_sync: crate::window_runner::ImeCursorSyncState,
    /// 本帧是否已处理应用层显式下发的 `WindowCommand::SetImeCursorArea`。
    explicit_ime_area_set: bool,
    /// Native Win32 HWND (stored as `isize`) for real-time modal drag ghost tracking.
    native_hwnd: Option<isize>,
    /// 本窗口作为 `DragProxy` 幽灵窗时，在自身独立 `Renderer` 上注册的共享快照纹理与本地外部槽位。
    drag_proxy_bound_snapshot: Option<(Arc<unbound_gpu::SharedSnapshotTexture>, u32)>,
}

impl<A: Application> WindowContext<A> {
    /// 基于给定应用实例与窗口配置创建独立窗口上下文。
    #[must_use]
    pub fn new(app: A, config: &WindowConfig) -> Self {
        *Self::new_boxed(app, config)
    }

    /// 按显式 [`crate::host_capabilities::HostCapabilities`] 创建独立窗口上下文。
    #[must_use]
    pub fn new_with_host_capabilities(
        app: A,
        config: &WindowConfig,
        host_capabilities: crate::host_capabilities::HostCapabilities,
    ) -> Self {
        *Self::new_boxed_with_host_capabilities(app, config, host_capabilities)
    }

    /// 直接在堆上构造独立窗口上下文，避免调用方在栈上传递或移动完整 `WindowContext<A>`。
    #[must_use]
    pub fn new_boxed(app: A, config: &WindowConfig) -> Box<Self> {
        Self::new_boxed_with_host_capabilities(
            app,
            config,
            crate::host_capabilities::HostCapabilities::desktop_app(),
        )
    }

    /// 直接在堆上按显式 [`crate::host_capabilities::HostCapabilities`] 构造独立窗口上下文。
    #[must_use]
    pub fn new_boxed_with_host_capabilities(
        app: A,
        config: &WindowConfig,
        host_capabilities: crate::host_capabilities::HostCapabilities,
    ) -> Box<Self> {
        let (w, h) = (config.width.max(1), config.height.max(1));
        let viewport = Vec2::new(w as f32, h as f32);
        let initial_outer_bounds = match config.position {
            WindowPosition::Physical { x, y } | WindowPosition::Logical { x, y } => {
                ScreenRect::new(x, y, w, h)
            }
            _ => ScreenRect::new(0, 0, w, h),
        };
        let mut runtime = AppRuntime::with_host_capabilities(app, viewport, host_capabilities);
        runtime.set_window_outer_bounds(initial_outer_bounds);
        // 若应用在 init() 中已通过 ctx.set_backdrop 显式指定后景材质，则以应用偏好为准，不再被 config.backdrop 覆写。
        if runtime.backdrop().is_none() && config.backdrop.is_some() {
            runtime.set_backdrop(config.backdrop);
        }
        runtime.set_clipboard(Box::new(unbound_platform::SystemClipboard::new()));
        let ctx = runtime.context();
        let theme_driver = ThemeTransitionDriver::new(
            ThemeSet::for_product_with_system_accent(
                ctx.preset,
                ctx.accent,
                ctx.resolved_system_accent(),
            ),
            ctx.theme,
        );
        let surface_alpha = match runtime.backdrop().or(config.backdrop) {
            Some(material) if material != WindowBackdropMaterial::None => {
                SurfaceAlpha::PreMultiplied
            }
            _ => config.surface_alpha,
        };
        runtime
            .context_mut()
            .sync_initial_frame_pacing_config(config.frame_pacing);
        Box::new(Self {
            runtime,
            frame_pacing_config: config.frame_pacing,
            pacer_visible: config.visible,
            pacer_minimized: false,
            pacer_occluded: false,
            pacer_focused: true,
            pacer_state_dirty: true,
            pacer_pending_immediate: false,
            pacer_pending_frame: false,
            pacer_pending_activity: false,
            renderer: None,
            surface: None,
            swapchain: None,
            dcomp_controller: None,
            config: config.clone(),
            pointer: Vec2::ZERO,
            modifiers: Modifiers::default(),
            last_frame: Instant::now(),
            swapchain_dirty: false,
            committed_request: (w, h),
            surface_alpha,
            scene_generation: 0,
            frame_dropped: false,
            os_scale: 1.0,
            frame_metrics: None,
            theme_driver,
            appearance: WindowAppearance::new(),
            live_motion_clock: unbound_widgets::LiveMotionClock::default(),
            live_motion_epoch: Instant::now(),
            external_gpu_slots: FxHashMap::default(),
            bound_snapshots: FxHashMap::default(),
            blur_tracker: unbound_gpu::TextureBlurSlotTracker::new(),
            bc7_fallback_pages: FxHashMap::default(),
            bc7_fallback_standalone: FxHashMap::default(),
            popup_host: PopupHostRegistry::new(),
            screen_origin: (initial_outer_bounds.x, initial_outer_bounds.y),
            outer_bounds: initial_outer_bounds,
            normal_bounds: Some(initial_outer_bounds),
            min_size: config.effective_min_size(),
            max_size: config.effective_max_size(),
            was_suspended: false,
            residency: {
                let mut residency = crate::WindowResidencyState::new();
                residency.set_visible(config.visible);
                residency
            },
            app_icon: host_capabilities
                .default_window_icon
                .then(crate::icon::AppIcon::framework_default),
            applied_icon_dark: None,
            splash_icon_light_slot: None,
            splash_icon_dark_slot: None,
            splash: None,
            startup_handle: None,
            deferred_show_on_first_frame: false,
            deferred_reveal: crate::DeferredRevealState::new(),
            deferred_hide: crate::DeferredHideState::new(),
            content_shield: crate::WindowContentShieldState::new(),
            first_frame_presented: false,
            software_surface_committed: false,
            viewport_pass_factories: Vec::new(),
            ime_allowed: None,
            ime_cursor_sync: crate::window_runner::ImeCursorSyncState::new(),
            explicit_ime_area_set: false,
            native_hwnd: None,
            drag_proxy_bound_snapshot: None,
        })
    }

    /// 返回窗口客户区左上角在屏幕物理坐标系中的原点。
    #[must_use]
    pub const fn screen_origin(&self) -> (i32, i32) {
        self.screen_origin
    }

    /// 返回当前窗口的零窗后台常驻状态快照。
    #[must_use]
    pub const fn residency(&self) -> crate::WindowResidencyState {
        self.residency
    }

    /// 返回当前窗口的内容护盾状态机只读引用。
    #[must_use]
    pub const fn content_shield(&self) -> &crate::WindowContentShieldState {
        &self.content_shield
    }

    /// 返回当前窗口延迟显现门控状态（只读）。
    pub const fn deferred_reveal(&self) -> &crate::DeferredRevealState {
        &self.deferred_reveal
    }

    /// 返回当前窗口的内容护盾状态机可变引用。
    pub fn content_shield_mut(&mut self) -> &mut crate::WindowContentShieldState {
        &mut self.content_shield
    }

    /// 返回当前窗口交换链缓冲槽数量（无交换链时按 `MAILBOX` 三缓冲上限保守估算为 `3`）。
    #[must_use]
    pub(crate) fn swapchain_image_count(&self) -> u32 {
        self.swapchain
            .as_ref()
            .map_or(3, Swapchain::image_count)
            .max(2)
    }

    /// 设置窗口客户区左上角在屏幕物理坐标系中的原点（供无头多窗与原生窗口移动事件同步）。
    pub fn set_screen_origin(&mut self, origin: (i32, i32)) {
        self.screen_origin = origin;
        self.outer_bounds.x = origin.0;
        self.outer_bounds.y = origin.1;
        self.runtime.set_window_outer_bounds(self.outer_bounds);
    }

    /// Returns the window outer frame top-left position in physical screen coordinates.
    #[must_use]
    pub const fn outer_position(&self) -> (i32, i32) {
        (self.outer_bounds.x, self.outer_bounds.y)
    }

    /// Returns the window outer frame bounds in physical screen coordinates.
    #[must_use]
    pub const fn outer_bounds(&self) -> ScreenRect {
        self.outer_bounds
    }

    /// Updates the window outer frame bounds in physical screen coordinates and syncs `AppRuntime`.
    pub fn set_outer_bounds(&mut self, bounds: ScreenRect) {
        self.outer_bounds = bounds;
        self.runtime.set_window_outer_bounds(bounds);
    }

    /// 更新并同步非最大化普通状态下的外框矩形。
    pub fn set_normal_bounds(&mut self, bounds: Option<ScreenRect>) {
        self.normal_bounds = bounds;
        self.runtime.set_window_normal_bounds(bounds);
    }

    /// 返回窗口在非最大化普通状态下的外框物理矩形。
    #[must_use]
    pub const fn normal_bounds(&self) -> Option<ScreenRect> {
        self.normal_bounds
    }

    /// 返回当前生效的最小逻辑尺寸约束。
    #[must_use]
    pub const fn min_size(&self) -> (u32, u32) {
        self.min_size
    }

    /// 返回当前生效的最大逻辑尺寸约束（`None` 表示对应轴无限制）。
    #[must_use]
    pub const fn max_size(&self) -> (Option<u32>, Option<u32>) {
        self.max_size
    }

    /// 运行时更新最小逻辑尺寸约束（`None` 表示取消限制）。
    pub fn set_min_size(&mut self, min_size: Option<(u32, u32)>) {
        let (w, h) = min_size.unwrap_or((0, 0));
        self.min_size = (w, h);
        self.config.min_width = w;
        self.config.min_height = h;
    }

    /// 运行时更新最大逻辑尺寸约束（`None` 表示取消限制；单轴 `0` 同样视为不限制）。
    pub fn set_max_size(&mut self, max_size: Option<(u32, u32)>) {
        let (max_w, max_h) = match max_size {
            Some((w, h)) => ((w > 0).then_some(w), (h > 0).then_some(h)),
            None => (None, None),
        };
        self.max_size = (max_w, max_h);
        self.config.max_width = max_w;
        self.config.max_height = max_h;
    }

    /// 按当前窗口的 `os_scale` 与 min/max 逻辑约束将目标物理像素尺寸钳制至合法范围。
    #[must_use]
    pub fn clamp_physical_size(&self, width: u32, height: u32) -> (u32, u32) {
        let scale = if self.os_scale.is_finite() && self.os_scale > 0.0 {
            self.os_scale
        } else {
            1.0
        };
        let min_w = if self.min_size.0 > 0 {
            ((self.min_size.0 as f32) * scale).round().max(1.0) as u32
        } else {
            1
        };
        let min_h = if self.min_size.1 > 0 {
            ((self.min_size.1 as f32) * scale).round().max(1.0) as u32
        } else {
            1
        };
        let max_w = self
            .max_size
            .0
            .filter(|&w| w > 0)
            .map(|w| (((w as f32) * scale).round().max(1.0) as u32).max(min_w));
        let max_h = self
            .max_size
            .1
            .filter(|&h| h > 0)
            .map(|h| (((h as f32) * scale).round().max(1.0) as u32).max(min_h));

        let mut clamped_w = width.max(1).max(min_w);
        let mut clamped_h = height.max(1).max(min_h);
        if let Some(mw) = max_w {
            clamped_w = clamped_w.min(mw);
        }
        if let Some(mh) = max_h {
            clamped_h = clamped_h.min(mh);
        }
        (clamped_w, clamped_h)
    }

    /// 设置窗口操作系统 DPI 缩放比例并同步至内部 [`AppRuntime`]。
    pub fn set_os_scale(&mut self, os_scale: f32) {
        let clamped = if os_scale.is_finite() && os_scale > 0.0 {
            os_scale
        } else {
            1.0
        };
        self.os_scale = clamped;
        self.runtime.context_mut().set_os_scale(clamped);
        let scale = self.runtime.context().effective_scale().max(0.01);
        let vp = self.runtime.context().viewport;
        self.outer_bounds.width = (vp.x * scale).round().max(1.0) as u32;
        self.outer_bounds.height = (vp.y * scale).round().max(1.0) as u32;
        self.runtime.set_window_outer_bounds(self.outer_bounds);
    }

    /// 计算窗口客户区在屏幕物理坐标系中的包围矩形。
    #[must_use]
    pub fn screen_bounds_physical(&self) -> unbound_math::Rect {
        let scale = self.runtime.context().effective_scale().max(0.01);
        let vp = self.runtime.context().viewport;
        unbound_math::Rect::new(
            self.screen_origin.0 as f32,
            self.screen_origin.1 as f32,
            vp.x * scale,
            vp.y * scale,
        )
    }

    /// 将本窗口局部逻辑坐标映射为屏幕物理坐标。
    #[must_use]
    pub fn local_to_screen_physical(&self, local_logical: Vec2) -> Vec2 {
        let scale = self.runtime.context().effective_scale().max(0.01);
        Vec2::new(
            self.screen_origin.0 as f32 + local_logical.x * scale,
            self.screen_origin.1 as f32 + local_logical.y * scale,
        )
    }

    /// 将屏幕物理坐标映射为本窗口局部逻辑坐标。
    #[must_use]
    pub fn screen_physical_to_local(&self, screen_physical: Vec2) -> Vec2 {
        let scale = self.runtime.context().effective_scale().max(0.01);
        Vec2::new(
            (screen_physical.x - self.screen_origin.0 as f32) / scale,
            (screen_physical.y - self.screen_origin.1 as f32) / scale,
        )
    }

    /// 访问当前窗口渲染器持有的共享 [`Gpu`] 引用计数句柄（若已初始化）。
    #[must_use]
    pub fn shared_gpu(&self) -> Option<Arc<Gpu>> {
        self.renderer.as_ref().map(Renderer::shared_gpu)
    }

    /// 注册 3D 视口自定义渲染通道工厂（窗口渲染器就绪时自动注册到渲染器）。
    #[must_use]
    pub fn with_viewport_pass_factory(
        mut self,
        factory: impl Fn() -> Box<dyn unbound_gpu::CustomViewportPass> + Send + Sync + 'static,
    ) -> Self {
        self.viewport_pass_factories
            .push(crate::window_host_core::RegisteredViewportPassFactory {
                id: None,
                factory: Box::new(factory),
            });
        self
    }

    /// 构造本窗口的 GPU 资源同步上下文借用视图。
    fn gpu_ops_context(&mut self) -> WindowGpuOpsContext<'_, A> {
        WindowGpuOpsContext {
            runtime: &mut self.runtime,
            renderer: &mut self.renderer,
            external_gpu_slots: &mut self.external_gpu_slots,
            bound_snapshots: &mut self.bound_snapshots,
            blur_tracker: &mut self.blur_tracker,
            bc7_fallback_pages: &mut self.bc7_fallback_pages,
            bc7_fallback_standalone: &mut self.bc7_fallback_standalone,
            viewport_pass_factories: &mut self.viewport_pass_factories,
        }
    }

    /// 在运行期追加 3D 视口自定义渲染通道工厂；若渲染器已就绪则立即注册（首帧渲染完成前保持占位槽位 `None`）。
    pub fn register_viewport_pass_factory(
        &mut self,
        factory: impl Fn() -> Box<dyn unbound_gpu::CustomViewportPass> + Send + Sync + 'static,
    ) {
        register_viewport_pass_factory(
            &mut self.runtime,
            self.renderer.as_mut(),
            &mut self.viewport_pass_factories,
            factory,
        );
    }

    /// 将所有已登记的 3D 视口通道工厂重新注册到当前窗口渲染器（首帧离屏渲染完成前不提前暴露槽位）。
    fn register_all_viewport_passes(&mut self) {
        register_all_viewport_passes(
            &mut self.runtime,
            self.renderer.as_mut(),
            &self.viewport_pass_factories,
        );
    }

    /// 判断本窗口当前是否处于最小化/遮挡暂停态，恢复可见时自动置位首帧强制刷新。
    /// 返回当前窗口按轻量可见性/最小化/遮挡状态与节流策略是否处于暂停渲染态（`Suspended`）。
    #[must_use]
    pub const fn is_suspended(&self) -> bool {
        !self.pacer_visible
            || (self.pacer_minimized && self.frame_pacing_config.suspend_when_minimized)
            || (self.pacer_occluded && self.frame_pacing_config.suspend_when_occluded)
    }

    /// 返回窗口当前保存的轻量帧率与节流配置快照。
    #[must_use]
    pub const fn frame_pacing_config(&self) -> unbound_platform::FramePacingConfig {
        self.frame_pacing_config
    }

    /// 记录窗口可见性变更（待下次进入本窗口平台回调时同步到 `state.pacer`）。
    pub(crate) fn set_pacer_visible(&mut self, visible: bool) {
        self.pacer_visible = visible;
        self.pacer_state_dirty = true;
    }

    /// 记录窗口最小化状态变更（待下次进入本窗口平台回调时同步到 `state.pacer`）。
    pub(crate) fn set_pacer_minimized(&mut self, minimized: bool) {
        self.pacer_minimized = minimized;
        self.pacer_state_dirty = true;
    }

    /// 记录窗口遮挡状态变更（待下次进入本窗口平台回调时同步到 `state.pacer`）。
    pub(crate) fn set_pacer_occluded(&mut self, occluded: bool) {
        self.pacer_occluded = occluded;
        self.pacer_state_dirty = true;
    }

    /// 记录窗口前台聚焦状态变更（待下次进入本窗口平台回调时同步到 `state.pacer`）。
    pub(crate) fn set_pacer_focused(&mut self, focused: bool) {
        self.pacer_focused = focused;
        self.pacer_state_dirty = true;
    }

    /// 更新窗口轻量节流挂起策略（待下次进入本窗口平台回调时同步到 `state.pacer`）。
    pub(crate) fn set_pacer_throttle_policy(
        &mut self,
        policy: unbound_platform::RenderThrottlePolicy,
    ) {
        self.frame_pacing_config.suspend_when_minimized = policy.suspend_when_minimized;
        self.frame_pacing_config.suspend_when_occluded = policy.suspend_when_occluded;
        self.pacer_state_dirty = true;
    }

    /// 标记跨窗或离屏路径请求的即时唤醒（在目标窗口下一次平台回调中落地到 `state.pacer`）。
    pub(crate) fn note_pending_pacer_immediate(&mut self) {
        self.pacer_pending_immediate = true;
    }

    /// 返回是否已排入待同步至底层节拍器的即时重绘唤醒标记。
    #[must_use]
    pub const fn has_pending_pacer_immediate(&self) -> bool {
        self.pacer_pending_immediate
    }

    /// 标记跨窗或离屏路径请求的常规帧唤醒（在目标窗口下一次平台回调中落地到 `state.pacer`）。
    pub(crate) fn note_pending_pacer_frame(&mut self) {
        self.pacer_pending_frame = true;
    }

    /// 标记跨窗或离屏路径记录的活跃信号（在目标窗口下一次平台回调中落地到 `state.pacer`）。
    pub(crate) fn note_pending_pacer_activity(&mut self) {
        self.pacer_pending_activity = true;
    }

    /// 从平台单一真相源 `state.pacer` 回写轻量配置与可见性/最小化/遮挡/聚焦镜像。
    pub(crate) fn sync_mirror_from_platform_pacer(&mut self, pacer: &FramePacer) {
        self.frame_pacing_config = pacer.pacing_config();
        self.pacer_visible = pacer.is_visible();
        self.pacer_minimized = pacer.is_minimized();
        self.pacer_occluded = pacer.is_occluded();
        self.pacer_focused = pacer.is_focused();
        self.pacer_state_dirty = false;
    }

    /// 将首次建窗配置及跨窗挂起的轻量显隐/策略/唤醒意图一次性落地到平台单一真相源 `state.pacer`。
    pub(crate) fn flush_pending_to_platform_pacer(&mut self, pacer: &mut FramePacer, now: Instant) {
        if self.pacer_state_dirty {
            pacer.set_pacing_config(self.frame_pacing_config);
            pacer.set_visible(self.pacer_visible);
            pacer.set_minimized(self.pacer_minimized);
            pacer.set_occluded(self.pacer_occluded);
            pacer.set_focused(self.pacer_focused);
            self.pacer_state_dirty = false;
        }
        if self.pacer_pending_activity {
            pacer.note_activity(now);
            self.pacer_pending_activity = false;
        }
        if self.pacer_pending_frame {
            pacer.request_frame(now);
            self.pacer_pending_frame = false;
        }
        if self.pacer_pending_immediate {
            pacer.request_immediate(now);
            self.pacer_pending_immediate = false;
        }
    }

    pub fn should_skip_frame_for_throttle(&mut self) -> bool {
        let high_priority = self.deferred_reveal.is_pending()
            || self.deferred_hide.is_pending()
            || self.content_shield.requires_high_priority_redraw();
        if self.is_suspended() && !high_priority {
            self.was_suspended = true;
            self.frame_dropped = true;
            return true;
        }
        if self.was_suspended {
            self.was_suspended = false;
            self.frame_dropped = true;
            self.swapchain_dirty = true;
            self.runtime.invalidate();
            // ADR 0030 & ADR 0034：Suspended 窗口恢复可见时直接吸附至目标主题终态，不补播过期动画。
            self.snap_theme_to_current_context();
        }
        false
    }

    /// 结合平台单一真相源 `state.pacer` 判断当前帧是否应因节流挂起而跳过。
    pub(crate) fn should_skip_frame_for_throttle_with_pacer(&mut self, pacer: &FramePacer) -> bool {
        let (skip, resumed) = WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .should_skip_frame_for_throttle(pacer);
        self.sync_mirror_from_platform_pacer(pacer);
        if resumed {
            // ADR 0030 & ADR 0034：Suspended 窗口恢复可见时直接吸附至目标主题终态，不补播过期动画。
            self.snap_theme_to_current_context();
        }
        skip
    }

    /// 处理操作系统会话锁定/切换或电源休眠/恢复事件（同步原生 Cloak 态），返回是否应立即请求重绘。
    pub(crate) fn apply_system_session_event_on_window(
        &mut self,
        pacer: &mut FramePacer,
        event: SystemSessionEvent,
        window: Option<&NativeWindow>,
    ) -> bool {
        let buffer_count = self.swapchain_image_count();
        let needs_redraw = WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .apply_system_session_event_with_buffer_count(pacer, event, buffer_count, window);
        self.sync_mirror_from_platform_pacer(pacer);
        needs_redraw
    }

    /// 处理操作系统会话锁定/切换或电源休眠/恢复事件（无头便捷入口），返回是否应立即请求重绘。
    #[cfg(test)]
    pub(crate) fn apply_system_session_event(
        &mut self,
        pacer: &mut FramePacer,
        event: SystemSessionEvent,
    ) -> bool {
        self.apply_system_session_event_on_window(pacer, event, None)
    }

    /// 处理窗口最小化状态切换（同步原生 Cloak 态）；恢复可见时吸附主题、强制全量失效并标记交换链重建。
    pub(crate) fn apply_minimized_event_on_window(
        &mut self,
        pacer: &mut FramePacer,
        minimized: bool,
        window: Option<&NativeWindow>,
    ) -> bool {
        let needs_redraw = WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .apply_minimized_event(pacer, minimized, window);
        self.sync_mirror_from_platform_pacer(pacer);
        if needs_redraw {
            self.snap_theme_to_current_context();
        }
        needs_redraw
    }

    /// 处理窗口最小化状态切换（无头便捷入口），返回是否应立即请求重绘。
    #[cfg(test)]
    pub(crate) fn apply_minimized_event(
        &mut self,
        pacer: &mut FramePacer,
        minimized: bool,
    ) -> bool {
        self.apply_minimized_event_on_window(pacer, minimized, None)
    }

    /// 若当前窗口处于隐藏态（含首帧尚未呈现）或已在等待复显，则挂起延迟复显并立即唤醒一帧渲染。
    ///
    /// 返回 `true` 表示本次显窗已延迟至新帧 `present`（或兜底路径）执行，调用方不得立刻 `set_visible(true)`。
    pub(crate) fn arm_deferred_reveal(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        activate_foreground: bool,
    ) -> bool {
        let currently_visible = self.residency.is_visible()
            && !(self.deferred_show_on_first_frame && !self.first_frame_presented);
        let buffer_count = self.swapchain_image_count();
        let armed = WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .arm_deferred_reveal(
            currently_visible,
            activate_foreground,
            &mut state.pacer,
            None,
            window,
            buffer_count,
        );
        self.sync_mirror_from_platform_pacer(&state.pacer);
        if armed {
            self.snap_theme_to_current_context();
        }
        armed
    }

    /// 消费挂起复显状态并在原生窗口上执行显窗与按需前台激活（透传重建/错误上下文以支持纯色清屏兜底）。
    pub(crate) fn finish_deferred_reveal_on_window_with_context(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        fallback: bool,
        swapchain_recreated_this_frame: bool,
        unrecoverable_error: bool,
    ) -> Option<crate::DeferredRevealAction> {
        let no_activate =
            self.config.role != WindowRole::Standard && self.config.floating_policy.no_activate;
        let restore_clear_alpha = if matches!(self.surface_alpha, SurfaceAlpha::Opaque) {
            1.0
        } else {
            0.0
        };
        let renderer = &mut self.renderer;
        let swapchain = &mut self.swapchain;
        let action = WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .finish_deferred_reveal(
            state,
            None,
            window,
            fallback,
            no_activate,
            swapchain_recreated_this_frame,
            unrecoverable_error,
            || {
                let (Some(r), Some(sc)) = (renderer.as_mut(), swapchain.as_mut()) else {
                    return false;
                };
                crate::window_host_core::try_present_solid_clear_color_frame(
                    r,
                    sc,
                    restore_clear_alpha,
                )
            },
        );
        self.sync_mirror_from_platform_pacer(&state.pacer);
        action
    }

    /// 消费挂起复显状态并在原生窗口上执行显窗与按需前台激活。
    pub(crate) fn finish_deferred_reveal_on_window(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        fallback: bool,
    ) -> Option<crate::DeferredRevealAction> {
        self.finish_deferred_reveal_on_window_with_context(state, window, fallback, false, false)
    }

    /// 若当前窗口可见或已在等待净帧隐藏，则保持窗口可见并立即驱动一帧无弹窗干净画面重绘。
    pub(crate) fn arm_deferred_hide(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) -> bool {
        let currently_visible = self.residency.is_visible()
            && !(self.deferred_show_on_first_frame && !self.first_frame_presented);
        let armed = WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .arm_deferred_hide(
            currently_visible,
            Instant::now(),
            &mut state.pacer,
            None,
            Some(window),
        );
        self.sync_mirror_from_platform_pacer(&state.pacer);
        armed
    }

    /// 若当前窗口可见或已在等待净帧最小化，则保持窗口可见并立即驱动一帧干净画面重绘后再执行真实最小化。
    pub(crate) fn arm_deferred_minimize(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) -> bool {
        let currently_visible = self.residency.is_visible()
            && !(self.deferred_show_on_first_frame && !self.first_frame_presented);
        let armed = WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .arm_deferred_minimize(
            currently_visible,
            Instant::now(),
            &mut state.pacer,
            None,
            Some(window),
        );
        self.sync_mirror_from_platform_pacer(&state.pacer);
        armed
    }

    /// 统一切换内容护盾激活态（含后台/遮挡/挂起态同步 Cloak 与非最小化多缓冲强制清零）。
    pub(crate) fn apply_content_shield_active(
        &mut self,
        active: bool,
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) -> bool {
        let buffer_count = self.swapchain_image_count();
        let pacer_suspended = state.pacer.is_suspended();
        let outcome = WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .apply_content_shield_active(
            active,
            iconic_placeholder,
            buffer_count,
            state.minimized,
            state.occluded,
            pacer_suspended,
            Some(&mut state.pacer),
            None,
            Some(window),
        );
        self.sync_mirror_from_platform_pacer(&state.pacer);
        outcome.cloaked_inactive_or_obscured
    }

    /// 无原生窗口句柄的跨窗护盾激活入口：同步内存状态机、非最小化多缓冲清零与即时唤醒标记，
    /// 返回是否命中后台/遮挡/挂起态同步 Cloak 路径以透传至原生层。
    pub(crate) fn apply_content_shield_active_headless(
        &mut self,
        active: bool,
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
    ) -> bool {
        let buffer_count = self.swapchain_image_count();
        let pacer_suspended = !self.pacer_visible
            || (self.pacer_minimized && self.frame_pacing_config.suspend_when_minimized)
            || (self.pacer_occluded && self.frame_pacing_config.suspend_when_occluded);
        let outcome = WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .apply_content_shield_active(
            active,
            iconic_placeholder,
            buffer_count,
            self.pacer_minimized,
            self.pacer_occluded,
            pacer_suspended,
            None,
            None,
            None,
        );
        if outcome.touched_shield {
            self.note_pending_pacer_immediate();
        }
        outcome.cloaked_inactive_or_obscured
    }

    /// 当净帧最小化降级为立即最小化时，走统一退场收口以同步 Cloak/Iconic 与 `pacer` 休眠状态。
    pub(crate) fn apply_deferred_minimize_completion(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) {
        WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .apply_deferred_exit_completion(
            crate::DeferredHideTarget::Minimize,
            Some(state),
            None,
            Some(window),
        );
        self.sync_mirror_from_platform_pacer(&state.pacer);
    }

    /// 零延迟同步 Cloak 瞬隐（`HideAfterImmediateCloak`）：先同步 Cloak 并置位净帧恢复门控，再隐藏窗口并休眠。
    pub(crate) fn apply_immediate_cloak_hide(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) {
        WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .apply_immediate_cloak_hide(Some(state), None, Some(window));
        self.sync_mirror_from_platform_pacer(&state.pacer);
    }

    /// 消费挂起净帧隐藏/最小化状态并在原生窗口上执行真实隐藏或最小化与休眠。
    pub(crate) fn finish_deferred_hide_on_window(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        fallback: bool,
    ) -> bool {
        let hid = WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .finish_deferred_hide(state, None, window, fallback)
        .is_some();
        self.sync_mirror_from_platform_pacer(&state.pacer);
        hid
    }

    /// 轮询净帧隐藏/最小化极短兜底超时；超时后消费挂起态并立即完成退出动作与休眠。
    pub(crate) fn poll_deferred_hide_timeout_on_window(
        &mut self,
        now: Instant,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) -> bool {
        let timed_out = WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .poll_deferred_hide_timeout(now, state, None, window)
        .is_some();
        self.sync_mirror_from_platform_pacer(&state.pacer);
        timed_out
    }

    /// 处理窗口可见性切换（同步原生 Cloak 态）；恢复可见时吸附主题、强制全量失效并标记交换链重建。
    pub(crate) fn apply_visibility_changed_event_on_window(
        &mut self,
        pacer: &mut FramePacer,
        visible: bool,
        window: Option<&NativeWindow>,
    ) -> bool {
        let needs_redraw = WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .apply_visibility_changed_event(pacer, visible, window);
        self.sync_mirror_from_platform_pacer(pacer);
        if needs_redraw {
            self.snap_theme_to_current_context();
        }
        needs_redraw
    }

    /// 处理窗口可见性切换（无头便捷入口），返回是否应立即请求重绘。
    #[cfg(test)]
    pub(crate) fn apply_visibility_changed_event(
        &mut self,
        pacer: &mut FramePacer,
        visible: bool,
    ) -> bool {
        self.apply_visibility_changed_event_on_window(pacer, visible, None)
    }

    /// 处理窗口遮挡状态切换（同步原生 Cloak 态）；解除遮挡时吸附主题并强制全量失效。
    pub(crate) fn apply_occluded_event_on_window(
        &mut self,
        pacer: &mut FramePacer,
        occluded: bool,
        window: Option<&NativeWindow>,
    ) -> bool {
        let needs_redraw = WindowThrottleLifecycle {
            was_suspended: &mut self.was_suspended,
            frame_dropped: &mut self.frame_dropped,
            swapchain_dirty: &mut self.swapchain_dirty,
            residency: &mut self.residency,
            deferred_reveal: &mut self.deferred_reveal,
            deferred_hide: &mut self.deferred_hide,
            content_shield: &mut self.content_shield,
            runtime: &mut self.runtime,
        }
        .apply_occluded_event(pacer, occluded, window);
        self.sync_mirror_from_platform_pacer(pacer);
        if needs_redraw {
            self.snap_theme_to_current_context();
        }
        needs_redraw
    }

    /// 处理窗口遮挡状态切换（无头便捷入口），返回是否应立即请求重绘。
    #[cfg(test)]
    pub(crate) fn apply_occluded_event(&mut self, pacer: &mut FramePacer, occluded: bool) -> bool {
        self.apply_occluded_event_on_window(pacer, occluded, None)
    }

    /// 同步 `PlatformEvent::Resized` 携带的最大化状态、物理视口、外框与非最大化常规外框。
    ///
    /// 在同步视口并触发应用层 `Resize` 事件前先更新 `window_maximized`，避免回调读到滞后一帧的状态；
    /// 当平台返回 `native_normal` 时直接采信，否则仅在非最大化状态下用当前外框刷新 `normal_bounds`。
    pub(crate) fn apply_resized_geometry(
        &mut self,
        width: u32,
        height: u32,
        os_scale: f32,
        maximized: bool,
        outer: ScreenRect,
        native_normal: Option<ScreenRect>,
    ) -> bool {
        if width == 0 || height == 0 {
            return false;
        }
        // 在同步视口与触发 on_resize 前先同步最大化状态，避免应用层读到滞后一帧的状态。
        self.runtime.context_mut().window_maximized = maximized;
        self.runtime
            .sync_physical_viewport(Vec2::new(width as f32, height as f32), os_scale);
        self.swapchain_dirty = true;
        self.set_outer_bounds(outer);
        if let Some(native_normal) = native_normal {
            self.set_normal_bounds(Some(native_normal));
        } else if !maximized {
            self.set_normal_bounds(Some(outer));
        }
        true
    }

    fn sync_os_scale(&mut self, window: &NativeWindow) -> f32 {
        sync_os_scale(&mut self.os_scale, window)
    }

    /// 将当前上下文中的主题立即吸附为终态（用于 Suspended 恢复可见或首帧初始化）。
    pub(crate) fn snap_theme_to_current_context(&mut self) {
        let (key, sys_accent) = {
            let ctx = self.runtime.context();
            let sys_accent = ctx.resolved_system_accent();
            (
                make_theme_snapshot_key(ctx.theme, ctx.preset, ctx.accent, sys_accent),
                sys_accent,
            )
        };
        self.theme_driver
            .snap_preset(key, sys_accent, self.renderer.as_mut());
        self.runtime.context_mut().theme_transition_remaining_secs = 0.0;
    }

    /// 无渲染器依赖地刷新本窗口 `theme_driver` 内部状态（供主窗隐藏态下托盘菜单等独立表面读取最新主题与强调色）。
    pub(crate) fn sync_theme_driver_without_renderer(&mut self) -> bool {
        let (key, sys_accent) = {
            let ctx = self.runtime.context();
            let sys_accent = ctx.resolved_system_accent();
            (
                make_theme_snapshot_key(ctx.theme, ctx.preset, ctx.accent, sys_accent),
                sys_accent,
            )
        };
        self.theme_driver
            .sync_preset_without_renderer(key, sys_accent)
    }

    /// 以协调器共享时钟同步本窗口主题过渡状态（无头测试与运行器共用接缝）。
    ///
    /// 返回 `true` 表示需要继续请求重绘；`Suspended` 窗口不唤醒，直接返回 `false`。
    pub(crate) fn sync_theme_state_at(
        &mut self,
        now_secs: f64,
        shared_trigger_secs: f64,
        policy: unbound_anim::MotionPolicy,
    ) -> bool {
        if self.is_suspended() {
            return false;
        }
        let (key, sys_accent, transition_cfg) = {
            let ctx = self.runtime.context();
            let sys_accent = ctx.resolved_system_accent();
            (
                make_theme_snapshot_key(ctx.theme, ctx.preset, ctx.accent, sys_accent),
                sys_accent,
                ctx.theme_transition,
            )
        };
        let outcome = self.theme_driver.sync_preset_at(
            key,
            sys_accent,
            transition_cfg,
            now_secs,
            shared_trigger_secs,
            policy,
        );
        self.runtime.context_mut().theme_transition_remaining_secs = outcome.remaining_secs;
        outcome.lut_updated
    }

    fn sync_theme_at(
        &mut self,
        window: &NativeWindow,
        now_secs: f64,
        shared_trigger_secs: f64,
    ) -> bool {
        let policy = self.runtime.motion_policy();
        let needs_upload = self.sync_theme_state_at(now_secs, shared_trigger_secs, policy);
        if !needs_upload {
            return false;
        }
        let Some(renderer) = &mut self.renderer else {
            // 渲染器尚未挂载（如设备丢失后的惰性重绑窗口），回滚已上传快照以便重绑后补传 4 KiB LUT。
            self.theme_driver.invalidate_uploaded();
            return false;
        };
        match self.theme_driver.upload_luts_to_renderer(renderer) {
            Ok(()) => {
                window.request_redraw();
            }
            Err(error) => {
                self.theme_driver.invalidate_uploaded();
                eprintln!("[unbound-app] Could not upload the theme LUT: {error:?}");
            }
        }
        true
    }

    /// 在共享 GPU 设备丢失时失效本窗口全部 GPU 侧缓存、主题 LUT 快照、字形图集、图标图集与资产图集。
    /// 释放本窗口独立 `Renderer` 上绑定的 `DragProxy` 共享快照外部纹理槽位。
    fn release_drag_proxy_snapshot_slot(&mut self) {
        let Some((snapshot, slot)) = self.drag_proxy_bound_snapshot.take() else {
            return;
        };
        if let Some(renderer) = self.renderer.as_mut() {
            // 先将外部槽位推入延迟解绑队列，再把共享快照 Arc 移交至 Renderer 延迟退役队列，
            // 确保其存活周期 >= deferred_external_slot_unbinds 解绑帧数，杜绝悬垂描述符与过早销毁。
            let _ = renderer.release_external_texture(slot);
            renderer.retire_shared_snapshot_arc(snapshot);
        }
    }

    /// 将源窗离屏光栅化产出的 [`unbound_gpu::SharedSnapshotTexture`] 绑定到本窗口独立 `Renderer`，
    /// 返回属于本窗口的外部 Bindless 纹理槽位（严格遵守逐窗图集与外部纹理槽位隔离）。
    fn bind_drag_proxy_shared_snapshot(
        &mut self,
        snapshot: Option<Arc<unbound_gpu::SharedSnapshotTexture>>,
    ) -> Option<u32> {
        let Some(new_snapshot) = snapshot else {
            self.release_drag_proxy_snapshot_slot();
            return None;
        };
        if let Some((cur_snapshot, cur_slot)) = self.drag_proxy_bound_snapshot.as_ref() {
            if Arc::ptr_eq(cur_snapshot, &new_snapshot) {
                return Some(*cur_slot);
            }
        }
        self.release_drag_proxy_snapshot_slot();
        use unbound_gpu::vk::Handle as _;
        let renderer = self.renderer.as_mut()?;
        if new_snapshot.view().is_null() || new_snapshot.sampler().is_null() {
            return None;
        }
        if new_snapshot
            .gpu()
            .is_some_and(|gpu| !Arc::ptr_eq(gpu, &renderer.gpu))
        {
            return None;
        }
        match renderer.register_external_texture(new_snapshot.view(), new_snapshot.sampler()) {
            Ok(slot) => {
                self.drag_proxy_bound_snapshot = Some((new_snapshot, slot));
                Some(slot)
            }
            Err(err) => {
                eprintln!("[unbound-app] Failed to bind DragProxy SharedSnapshotTexture: {err:?}");
                None
            }
        }
    }

    pub(crate) fn invalidate_gpu_state_for_device_lost(&mut self) {
        self.drag_proxy_bound_snapshot = None;
        self.splash_icon_light_slot = None;
        self.splash_icon_dark_slot = None;
        self.external_gpu_slots.clear();
        self.bound_snapshots.clear();
        self.runtime.on_snapshot_pool_device_lost();
        self.blur_tracker = unbound_gpu::TextureBlurSlotTracker::new();
        self.bc7_fallback_pages.clear();
        self.bc7_fallback_standalone.clear();
        self.runtime.clear_deferred_gpu_queues();
        self.runtime
            .asset_hub_mut()
            .invalidate_all_external_textures();
        self.runtime.asset_hub_mut().invalidate_all_video_surfaces();
        self.runtime.invalidate_all_viewport_slots();
        self.runtime.asset_hub_mut().invalidate_all_bc7_pages();
        self.runtime.asset_hub_mut().invalidate_all_tile_atlas();
        self.runtime.asset_hub_mut().invalidate_all_rgba_atlas();
        self.runtime.asset_hub_mut().set_bc7_gpu_backed(false);
        self.runtime
            .asset_hub_mut()
            .set_tile_atlas_gpu_backed(false);
        self.runtime.asset_hub_mut().set_gpu_device_luid(None);
        // 新建 Renderer 初始仅含占位 LUT，必须失效已上传快照以强制下一帧全量重传 4 KiB 主题 LUT。
        self.theme_driver.invalidate_uploaded();
        // 清空图标与字形图集缓存并请求全量场景重建，确保下一帧把全部可见字形与图标重新上传至新 AtlasSet。
        let _ = self.runtime.render_captures_mut().on_device_lost(None);
        self.runtime.clear_icon_atlas();
        self.runtime.request_full_rebuild();
    }

    fn sync_appearance(&mut self, window: &NativeWindow) {
        WindowAppearanceHost {
            appearance: &mut self.appearance,
            renderer: &mut self.renderer,
            surface_alpha: &mut self.surface_alpha,
            swapchain_dirty: &mut self.swapchain_dirty,
            app_icon: self.app_icon.as_ref(),
            applied_icon_dark: &mut self.applied_icon_dark,
        }
        .sync_appearance(&self.runtime, &self.theme_driver, window);
        let transparent_backdrop = self.appearance.applied_clear_alpha() < 0.999;
        self.runtime.context_mut().backdrop_active = transparent_backdrop;
        if let Some(pref) = self.runtime.context_mut().take_pending_corner_preference() {
            let _ = window.set_corner_preference(pref);
        }
        self.theme_driver
            .set_transparent_backdrop(transparent_backdrop);
    }

    fn process_external_texture_ops(
        &mut self,
        ops: Vec<ExternalTextureOp>,
        window: &NativeWindow,
    ) -> bool {
        self.gpu_ops_context()
            .process_external_texture_ops(ops, window)
    }

    fn process_managed_external_texture_ops(
        &mut self,
        ops: Vec<ManagedExternalTextureOp>,
        window: &NativeWindow,
    ) -> bool {
        self.gpu_ops_context()
            .process_managed_external_texture_ops(ops, window)
    }

    /// 消费本窗口的视频表面上传、离屏驱逐与释放操作，并将分配结果回写至 `AssetHub`。
    /// 返回 `true` 表示上传过程中捕获到 `DeviceLost`，调用方须立即短路并触发共享设备恢复。
    fn process_video_surface_ops(
        &mut self,
        ops: Vec<VideoSurfaceOp>,
        texture_blurs: &mut [crate::TextureBlurRequest],
        window: &NativeWindow,
    ) -> bool {
        self.gpu_ops_context()
            .process_video_surface_ops(ops, Some(texture_blurs), window)
    }

    /// 执行本窗口外部纹理与视频表面的零拷贝 GPU 高斯模糊 Pass 并缓存输出槽位。
    fn process_texture_blurs(
        &mut self,
        requests: &[crate::TextureBlurRequest],
        window: &NativeWindow,
    ) -> bool {
        self.gpu_ops_context()
            .process_texture_blurs(requests, window)
    }

    /// 同步本窗口活跃的 3D 视口离屏渲染目标、暂停未挂载/零尺寸视口，并回写 Bindless 槽位及派发计数。
    /// 返回 `true` 表示同步过程中捕获到 `DeviceLost`，调用方须立即短路并触发共享设备恢复。
    fn sync_custom_viewports(
        &mut self,
        entries: &[crate::CustomViewportFrameEntry],
        window: &NativeWindow,
    ) -> bool {
        self.gpu_ops_context()
            .sync_custom_viewports(entries, window)
    }

    fn process_bc7_ops(&mut self, ops: Vec<Bc7GpuOp>, window: &NativeWindow) {
        self.gpu_ops_context().process_bc7_ops(ops, window, false);
    }

    fn process_tile_atlas_ops(&mut self, ops: Vec<TileAtlasOp>, window: &NativeWindow) {
        self.gpu_ops_context().process_tile_atlas_ops(ops, window);
    }

    /// 严格按“先停用交换链与表面、再释放窗口级 `Renderer`”的顺序回收本窗口 GPU 资源。
    pub fn destroy_vulkan(&mut self) {
        if let Some(renderer) = self.renderer.as_mut() {
            let _ = renderer.wait_all_in_flight_and_unbind_preview();
            self.runtime.clear_bound_frame_preview_slots();
            let gpu = renderer.shared_gpu();
            let _ = self
                .runtime
                .render_captures_mut()
                .on_window_closed(Some(&gpu));
        } else {
            self.runtime.clear_bound_frame_preview_slots();
            let _ = self.runtime.render_captures_mut().on_window_closed(None);
        }
        self.release_drag_proxy_snapshot_slot();
        let mut swapchain = self.swapchain.take();
        let mut surface = self.surface.take();
        self.gpu_ops_context().destroy_window_vulkan(
            &mut swapchain,
            &mut surface,
            VulkanWaitStrategy::PerWindowFenceAndFreeAtlases,
        );
    }
}

impl<A: Application> Drop for WindowContext<A> {
    fn drop(&mut self) {
        self.destroy_vulkan();
    }
}

/// 原生窗口创建完成时的可选宿主回调钩子（例如挂载系统托盘）。
pub type WindowCreatedHook = Box<dyn FnMut(WindowId, &NativeWindow) + 'static>;

/// 每扇窗口构建视图与提交 GPU 绘制前执行的可选宿主回调钩子。
///
/// 回调在 UI 线程上接收当前窗口的 [`WindowId`] 与对应 [`AppRuntime`] 可变引用，
/// 可安全访问 `runtime.asset_hub_mut()`、`runtime.app_mut()` 与 `runtime.state_mut()`
/// 完成外部纹理上传或帧前资产同步；返回的 [`DirtyFlags`] 用于指示本帧是否发生变更
/// 并需要触发视图失效与下一帧唤醒。
pub type BeforeRenderHook<A> = Box<dyn FnMut(WindowId, &mut AppRuntime<A>) -> DirtyFlags + 'static>;

/// 携带帧前渲染上下文（[`crate::BeforeRenderContext`]）的回调钩子（ADR-0133）。
pub type BeforeRenderContextHook<A> =
    Box<dyn FnMut(WindowId, &mut crate::BeforeRenderContext<'_, A>) -> DirtyFlags + 'static>;

/// 共享 GPU 发生设备丢失并即将销毁旧 `VkDevice` 前执行的可选宿主预清理钩子。
///
/// 应用层可在此回调中主动释放所有外部持有的共享 [`Arc<Gpu>`] 派生资源（如 3D 视口、
/// 视频管线或后台渲染任务引用），确保框架随后调用 `Arc::try_unwrap` 时强引用计数归 `1`。
pub type BeforeGpuRecoveryHook = Box<dyn FnMut() + 'static>;

/// 多窗口运行器配置。
pub struct MultiWindowConfig<A: Application> {
    /// 主窗口初始配置。
    pub primary_config: WindowConfig,
    /// 主窗口绑定的宿主能力集（次窗默认继承，可通过 `MultiWindowFactory::host_capabilities` 或单窗打开请求覆写）。
    pub host_capabilities: crate::host_capabilities::HostCapabilities,
    /// 每个主/辅助原生窗口创建完成后的可选回调钩子。
    pub on_window_created: Option<WindowCreatedHook>,
    /// 每扇窗口每帧渲染前的可选回调钩子（用于外部纹理上传与帧前资产同步）。
    pub on_before_render: Option<BeforeRenderHook<A>>,
    /// 每扇窗口每帧渲染前的受管上下文回调钩子（对称暴露 `AppRuntime` 与主帧后 ROI Blit 捕获调度）。
    pub on_before_render_context: Option<BeforeRenderContextHook<A>>,
    /// 共享 GPU 发生设备丢失、销毁旧设备前的可选预清理钩子。
    pub on_before_gpu_recovery: Option<BeforeGpuRecoveryHook>,
    /// 可选的浅/深双态应用图标（未提供时自动使用框架默认双态图标）。
    pub app_icon: Option<crate::icon::AppIcon>,
    /// 主窗口单窗口同宿启动画面配置（默认关闭以保持既有调用方零变化；开启后自动零白屏冷启动）。
    pub splash: crate::splash::SplashConfig,
    /// 可选的外部启动就绪句柄（未提供时主窗首帧自动就绪并在最短防闪烁驻留后淡出）。
    pub startup_handle: Option<crate::splash::StartupHandle>,
    /// 可选的应用级 Vulkan 管线缓存文件路径（未提供时回退框架默认 OS 缓存路径）。
    pub pipeline_cache_path: Option<std::path::PathBuf>,
    /// 多窗口共享的控制面网关启动配置。
    #[cfg(feature = "control-plane")]
    pub control_plane_config: ControlPlaneConfig,
    /// 多窗口共享的 UI 主线程 `app.*` 控制面扩展处理器。
    #[cfg(feature = "control-plane")]
    pub control_extension: Option<ExtensionCallback<A>>,
    /// 应用级自定义控制面业务命令元信息列表（网关启动后自动注册）。
    #[cfg(feature = "control-plane")]
    pub custom_commands: Vec<ControlCommandSpec>,
    /// 并发无锁的后台网关扩展处理器（网关启动后自动绑定，在连接工作线程直接执行）。
    #[cfg(feature = "control-plane")]
    pub gateway_extension: Option<GatewayExtensionCallback>,
}

impl<A: Application> MultiWindowConfig<A> {
    /// 按显式 [`crate::host_capabilities::HostProfile`] 构造多窗口配置。
    #[must_use]
    pub fn with_host(
        profile: crate::host_capabilities::HostProfile,
        primary_config: WindowConfig,
    ) -> Self {
        Self::with_host_capabilities(profile.capabilities(), primary_config)
    }

    /// 按显式 [`crate::host_capabilities::HostCapabilities`] 构造多窗口配置。
    #[must_use]
    pub fn with_host_capabilities(
        host_capabilities: crate::host_capabilities::HostCapabilities,
        primary_config: WindowConfig,
    ) -> Self {
        Self {
            primary_config,
            host_capabilities,
            on_window_created: None,
            on_before_render: None,
            on_before_render_context: None,
            on_before_gpu_recovery: None,
            app_icon: None,
            splash: crate::splash::SplashConfig::disabled(),
            startup_handle: None,
            pipeline_cache_path: None,
            #[cfg(feature = "control-plane")]
            control_plane_config: ControlPlaneConfig::default()
                .with_policy(host_capabilities.control_plane_policy),
            #[cfg(feature = "control-plane")]
            control_extension: None,
            #[cfg(feature = "control-plane")]
            custom_commands: Vec::new(),
            #[cfg(feature = "control-plane")]
            gateway_extension: None,
        }
    }

    /// 计算经主窗宿主能力收敛后的原生 [`WindowConfig`]（完整保留调用方 `decorations`）。
    #[must_use]
    pub fn resolve_primary_window_config(&self) -> WindowConfig {
        self.host_capabilities
            .apply_to_window_config(self.primary_config.clone())
    }

    /// 判断主窗是否应执行桌面专属启动预热。
    #[must_use]
    pub const fn should_run_desktop_startup_warmup(&self) -> bool {
        self.host_capabilities.desktop_startup_warmup
    }

    /// 按主窗宿主能力裁决本次启动是否应进入无头自动分流。
    #[must_use]
    pub const fn should_route_headless(&self, launch: crate::launch::LaunchOptions) -> bool {
        self.host_capabilities.effective_headless_routing(launch)
    }

    /// 按主窗宿主能力与启动参数收敛控制面配置。
    #[cfg(feature = "control-plane")]
    #[must_use]
    pub fn resolve_control_plane_config(
        &self,
        launch: crate::launch::LaunchOptions,
    ) -> ControlPlaneConfig {
        self.control_plane_config
            .clone()
            .apply_launch_options_for_host(launch, &self.host_capabilities)
    }

    /// 绑定窗口创建完成回调钩子。
    #[must_use]
    pub fn with_on_window_created(
        mut self,
        hook: impl FnMut(WindowId, &NativeWindow) + 'static,
    ) -> Self {
        self.on_window_created = Some(Box::new(hook));
        self
    }

    /// 绑定每帧渲染前回调钩子（主窗口、标准辅助窗口与浮动窗口均在渲染前触发）。
    #[must_use]
    pub fn with_on_before_render(
        mut self,
        hook: impl FnMut(WindowId, &mut AppRuntime<A>) -> DirtyFlags + 'static,
    ) -> Self {
        self.on_before_render = Some(Box::new(hook));
        self
    }

    /// 绑定携带受管离屏快照宿主的每帧渲染前上下文回调钩子（ADR-0117）。
    #[must_use]
    pub fn with_on_before_render_context(
        mut self,
        hook: impl FnMut(WindowId, &mut crate::BeforeRenderContext<'_, A>) -> DirtyFlags + 'static,
    ) -> Self {
        self.on_before_render_context = Some(Box::new(hook));
        self
    }

    /// 绑定共享 GPU 设备丢失前的预清理回调钩子（用于在销毁旧设备前释放应用层持有的共享 GPU 引用）。
    #[must_use]
    pub fn with_on_before_gpu_recovery(mut self, hook: impl FnMut() + 'static) -> Self {
        self.on_before_gpu_recovery = Some(Box::new(hook));
        self
    }

    /// 绑定应用图标（支持浅/深双态；未调用时默认使用框架内置浅/深双态图标）。
    #[must_use]
    pub fn with_app_icon(mut self, icon: crate::icon::AppIcon) -> Self {
        self.app_icon = Some(icon);
        self
    }

    /// 启用并配置主窗口单窗口同宿启动画面（自动零白屏冷启动并居中展示当前主题对应图标）。
    #[must_use]
    pub fn with_splash(mut self, splash: crate::splash::SplashConfig) -> Self {
        self.splash = splash;
        self
    }

    /// 绑定外部启动就绪句柄，用于在后台初始化完成后主动推进启动画面淡出。
    #[must_use]
    pub fn with_startup_handle(mut self, handle: crate::splash::StartupHandle) -> Self {
        self.startup_handle = Some(handle);
        self
    }

    /// 绑定应用级 Vulkan 管线缓存文件路径（便携模式或自定义数据目录可借此隔离管线缓存）。
    #[must_use]
    pub fn with_pipeline_cache_path(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.pipeline_cache_path = Some(path.into());
        self
    }

    /// 覆盖多窗口控制面网关启动配置。
    #[cfg(feature = "control-plane")]
    #[must_use]
    pub fn with_control_plane_config(mut self, config: ControlPlaneConfig) -> Self {
        self.control_plane_config = config;
        self
    }

    /// 绑定多窗口共享的 UI 主线程 `app.*` 控制面扩展处理器。
    #[cfg(feature = "control-plane")]
    #[must_use]
    pub fn with_control_extension(mut self, extension: ExtensionCallback<A>) -> Self {
        self.control_extension = Some(extension);
        self
    }

    /// 注册应用级自定义控制面业务命令元信息（供 `GET /commands` 与 `/mcp` 自省暴露）。
    #[cfg(feature = "control-plane")]
    #[must_use]
    pub fn with_custom_commands(mut self, commands: Vec<ControlCommandSpec>) -> Self {
        self.custom_commands = commands;
        self
    }

    /// 绑定并发无锁的后台网关扩展处理器（在连接工作线程直接执行，返回 `None` 时回落至 `control_extension`）。
    #[cfg(feature = "control-plane")]
    #[must_use]
    pub fn with_gateway_extension(mut self, extension: GatewayExtensionCallback) -> Self {
        self.gateway_extension = Some(extension);
        self
    }
}

use unbound_platform::FloatingLiveSync;

/// 待创建的原生窗口请求及其可选发起方元数据 `(requester_id, tag)` 与单窗宿主能力覆写。
#[derive(Clone, Debug)]
struct PendingWindowRequest {
    config: WindowConfig,
    floating_origin: Option<(WindowId, u64)>,
    defer_show_on_first_frame: bool,
    host_capabilities: Option<crate::host_capabilities::HostCapabilities>,
}

impl PendingWindowRequest {
    fn plain(config: WindowConfig) -> Self {
        Self {
            config,
            floating_origin: None,
            defer_show_on_first_frame: false,
            host_capabilities: None,
        }
    }

    fn plain_with_host(
        config: WindowConfig,
        host_capabilities: crate::host_capabilities::HostCapabilities,
    ) -> Self {
        Self {
            config,
            floating_origin: None,
            defer_show_on_first_frame: false,
            host_capabilities: Some(host_capabilities),
        }
    }

    fn floating(mut config: WindowConfig, requester_id: WindowId, tag: u64) -> Self {
        let defer_show = config.role == WindowRole::Ghost && config.visible;
        if defer_show {
            // 幽灵窗首帧提交前保持原生隐藏态，待首帧 present 后再无激活显现，杜绝空壳闪烁。
            config.visible = false;
        }
        Self {
            config,
            floating_origin: Some((requester_id, tag)),
            defer_show_on_first_frame: defer_show,
            host_capabilities: None,
        }
    }
}

fn ensure_launch_token(config: &mut WindowConfig) -> WindowLaunchToken {
    if let Some(token) = config.launch_token {
        token
    } else {
        let token = WindowLaunchToken::next();
        config.launch_token = Some(token);
        token
    }
}

const fn is_drag_proxy_purpose(purpose: Option<GhostPurpose>) -> bool {
    matches!(purpose, Some(GhostPurpose::DragProxy))
}

fn matches_pending_drag_proxy(config: &WindowConfig, proxy: &crate::DragProxyGhostState) -> bool {
    if !proxy.spawn_pending || config.role != WindowRole::Ghost {
        return false;
    }
    if let Some(purpose) = config
        .ghost_purpose
        .or(config.floating_policy.ghost_purpose)
    {
        if !matches!(purpose, GhostPurpose::DragProxy) {
            return false;
        }
    }
    match (proxy.launch_token, config.launch_token) {
        (Some(expected), Some(actual)) => expected == actual,
        (Some(_), None) => false,
        (None, _) => true,
    }
}

/// Physical screen-space geometry snapshot for a registered application window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowGeometry {
    /// Unique platform window identifier.
    pub id: WindowId,
    /// Window role (`Standard`, `Ghost`, or `FloatingIsland`).
    pub role: WindowRole,
    /// Outer frame top-left position in physical screen coordinates.
    pub outer_position: (i32, i32),
    /// Outer frame bounds in physical screen coordinates.
    pub outer_bounds: ScreenRect,
    /// Client-area top-left origin in physical screen coordinates.
    pub client_origin: (i32, i32),
    /// Effective DPI * UI scale factor.
    pub effective_scale: f32,
    /// Whether the window is currently visible.
    pub visible: bool,
    /// Whether the window ignores pointer hit-testing (`click_through`).
    pub click_through: bool,
    /// 当前窗口是否有效接受跨窗停靠落点（综合可见性、非穿透/非幽灵、显式开关、不透明覆盖层与全屏态）。
    pub accepts_dock_drop: bool,
}

impl WindowGeometry {
    /// Returns `true` when the given physical screen pixel lies inside `outer_bounds`.
    #[must_use]
    pub const fn contains_screen_pos(&self, screen_x: i32, screen_y: i32) -> bool {
        if self.outer_bounds.width == 0 || self.outer_bounds.height == 0 {
            return false;
        }
        let x = screen_x as i64;
        let y = screen_y as i64;
        let left = self.outer_bounds.x as i64;
        let top = self.outer_bounds.y as i64;
        let right = left + self.outer_bounds.width as i64;
        let bottom = top + self.outer_bounds.height as i64;
        x >= left && x < right && y >= top && y < bottom
    }

    /// Returns `true` when the given physical screen point lies inside `outer_bounds`.
    #[must_use]
    pub fn contains_screen_vec2(&self, screen_physical: Vec2) -> bool {
        if self.outer_bounds.width == 0 || self.outer_bounds.height == 0 {
            return false;
        }
        let left = self.outer_bounds.x as f32;
        let top = self.outer_bounds.y as f32;
        let right = left + self.outer_bounds.width as f32;
        let bottom = top + self.outer_bounds.height as f32;
        screen_physical.x >= left
            && screen_physical.x < right
            && screen_physical.y >= top
            && screen_physical.y < bottom
    }
}

/// 多窗口共享 `VkDevice` 的运行时协调器。
/// Composite visual payload rendered inside the persistent `GhostPurpose::DragProxy` window.
#[derive(Debug)]
pub struct DragProxyCompositePayload {
    /// Shared offscreen GPU snapshot texture of the dragged item (if captured).
    pub snapshot: Option<unbound_gpu::SharedSnapshotTexture>,
    /// Unified HUD specification rendered alongside the preview.
    pub hud_spec: unbound_widgets::DragFeedbackHudSpec,
    /// Logical size of the preview body in dp.
    pub preview_size: Vec2,
    /// Total selected item count (`>= 2` displays the count badge).
    pub total_count: usize,
    /// Rounded corner radius of the preview body in dp.
    pub corner_radius: f32,
    /// Preview opacity in `0.0..=1.0`.
    pub opacity: f32,
}

pub use unbound_platform::PendingShieldLiveSync;

pub struct MultiWindowCoordinator<A: Application> {
    registry: WindowRegistry<Box<WindowContext<A>>>,
    shared_gpu: Option<Arc<Gpu>>,
    pending_windows: VecDeque<PendingWindowRequest>,
    pending_created_configs: VecDeque<PendingWindowRequest>,
    pending_window_close_requests: Vec<WindowId>,
    deferred_window_closes: Vec<WindowId>,
    /// 是否已收到进程级退出请求（来自 [`WindowCommand::ExitApp`] 或外部工作区宿主透传）。
    pending_app_exit: bool,
    window_acquire_strategy: WindowAcquireStrategy,
    pending_popup_syncs: Vec<(u64, PopupWindowConfig)>,
    pending_popup_closes: Vec<u64>,
    native_popup_owners: FxHashMap<WindowId, (u64, WindowId)>,
    floating_window_owners: FxHashMap<WindowId, WindowId>,
    floating_host: FloatingHost,
    focused_window_id: Option<WindowId>,
    /// 进程内窗口最近激活序（MRU，索引 0 为最近激活窗口），在 OS Z 序探测不支持时作为回退序。
    mru_window_order: Vec<WindowId>,
    /// OS 顶层窗口 Z 序与拖拽探测接口（默认走真实平台，支持测试注入 `VirtualPlatformDnD`）。
    drag_probe: Arc<dyn PlatformDragProbe>,
    headless_work_areas: Vec<MonitorWorkArea>,
    pending_floating_live_syncs: FxHashMap<WindowId, FloatingLiveSync>,
    /// 跨窗口定向内容护盾与 Cloak-Before-Reveal 待同步队列。
    pending_shield_syncs: FxHashMap<WindowId, PendingShieldLiveSync>,
    /// 本轮事件泵末尾待激活并置顶到前台的目标原生窗口 ID 队列。
    pending_window_activations: Vec<WindowId>,
    primary_config: WindowConfig,
    primary_host_capabilities: crate::host_capabilities::HostCapabilities,
    factory: Box<dyn MultiWindowFactory<A>>,
    on_window_created: Option<WindowCreatedHook>,
    pub(crate) on_before_render: Option<BeforeRenderHook<A>>,
    pub(crate) on_before_render_context: Option<BeforeRenderContextHook<A>>,
    pub(crate) on_before_gpu_recovery: Option<BeforeGpuRecoveryHook>,
    app_icon: Option<crate::icon::AppIcon>,
    primary_splash: crate::splash::SplashConfig,
    primary_startup_handle: Option<crate::splash::StartupHandle>,
    pipeline_cache_path: Option<std::path::PathBuf>,
    primary_deferred_show: bool,
    /// 启动期里程碑零侵入追踪器（未启用时零运行时开销）。
    startup_trace: crate::startup_trace::StartupTrace,
    /// 与原生建窗并发重叠的后台 `Gpu::new` 预热线程句柄（仅 Windows 窗口化路径使用）。
    preloaded_gpu: Option<std::thread::JoinHandle<Result<Gpu, unbound_gpu::GpuError>>>,
    /// 在 `CreateWindowExW` 前已收敛完毕的预热 `Gpu` 结果（避免重复创建设备）。
    preloaded_gpu_ready: Option<Result<Gpu, unbound_gpu::GpuError>>,
    /// 与原生建窗并发重叠的后台 `SharedFontDb` 核心字体预热线程句柄。
    preloaded_font_db: Option<std::thread::JoinHandle<()>>,
    /// 首帧呈现后一次性后台能力（Tier 1 管线预热与全量系统字体扫描）是否已触发。
    post_present_warmup_triggered: bool,
    waker: Option<Arc<dyn Fn() + Send + Sync>>,
    /// 多窗口共享主题过渡单调时钟基准。
    theme_clock_epoch: Instant,
    /// 最近一次全局主题切换对应的共享触发时间戳（秒），确保并排可见窗口同拍推进。
    shared_theme_trigger: Option<(ThemeSnapshotKey, f64)>,
    /// 多窗几何快照脏标记（仅在窗口位置/尺寸/可见性/集合变化时置位，避免拖拽每像素重复广播）。
    geometries_dirty: bool,
    /// 最近一次广播给各窗口运行时的几何快照，用于等值去重。
    last_broadcast_geometries: Option<Arc<Vec<WindowGeometry>>>,
    /// 累计实际执行全窗几何广播的次数（用于节流验证与诊断）。
    geometry_broadcast_count: u64,
    /// 进程级唯一拖拽会话互斥仲裁器（防止数据拖拽与工作区拖拽串台）。
    drag_arbitrator: unbound_workspace::DragSessionArbitrator,
    /// 当前驱动 `GhostPurpose::DragProxy` 展示的统一无焦点反馈胶囊规格。
    active_drag_hud: Option<unbound_widgets::DragFeedbackHudSpec>,
    /// Composite visual payload (`SharedSnapshotTexture` + HUD + count badge) for `DragProxy`.
    active_drag_composite: Option<DragProxyCompositePayload>,
    /// 应用层通过 `WindowCommand::SyncDragProxyComposite` 同步的透明代理窗复合渲染内容。
    active_drag_proxy_content: Option<crate::DragProxyContent>,
    /// 源窗离屏光栅化后的 `DragProxy` 共享快照纹理缓存（同次拖拽内按 `Arc` 指针与 DPI 复用）。
    active_drag_proxy_shared_snapshot: Option<Arc<unbound_gpu::SharedSnapshotTexture>>,
    /// 与 `active_drag_proxy_shared_snapshot` 对应的源窗原始快照指针及采样 DPI。
    active_drag_proxy_source_snapshot: Option<(Arc<unbound_widgets::DragSnapshotComposite>, f32)>,
    /// Count of cross-window hover wakes issued to target windows.
    cross_drag_wake_count: u64,
    /// 窗口 `WindowDrag` 期间的可选不透明度覆写表（默认保持 `1.0` 不透明）。
    window_opacities: FxHashMap<WindowId, f32>,
    /// 各窗口当前保捕获视觉隐身状态表（供 L1 离屏仿真测试与几何命中判断查询）。
    window_visual_stealth: FxHashMap<WindowId, bool>,
    /// 各窗口（含 `Standard` 阶段 1 临时活窗）当前定向鼠标穿透状态表。
    window_click_through: FxHashMap<WindowId, bool>,
    /// 数据拖拽悬停未激活 Tab 的 500ms 自动切页计时器。
    tab_hover_timer: unbound_workspace::TabHoverActivateTimer,
    /// 多窗口共享的控制面网关配置。
    #[cfg(feature = "control-plane")]
    control_config: ControlPlaneConfig,
    /// 多窗口共享的控制面网关实例。
    #[cfg(feature = "control-plane")]
    control_gateway: Option<ControlPlaneGateway>,
    /// 各窗口对应的控制面接收句柄。
    #[cfg(feature = "control-plane")]
    control_handles: FxHashMap<WindowId, ControlBridgeHandle>,
    /// 宿主自定义 `app.*` 扩展处理器。
    #[cfg(feature = "control-plane")]
    control_extension: Option<ExtensionCallback<A>>,
    /// 宿主注册的自定义控制面业务命令元信息列表（网关启动后自动写入）。
    #[cfg(feature = "control-plane")]
    control_custom_commands: Vec<ControlCommandSpec>,
    /// 宿主注册的并发无锁后台网关扩展处理器（网关启动后自动绑定）。
    #[cfg(feature = "control-plane")]
    control_gateway_extension: Option<GatewayExtensionCallback>,
    /// 自绘 Fluent 托盘上下文菜单宿主状态机。
    tray_menu_host: TrayCustomMenuHost,
    /// 预热隐藏托盘菜单原生窗的独立 Vulkan 呈现态（共享 `shared_gpu`，隐藏态 0 FPS 绝不渲染）。
    tray_menu_surface: Option<TrayMenuWindowSurface>,
    /// 当前活跃自绘托盘菜单归属的业务窗口标识（用于反查对应 `ManagedTrayHost`）。
    tray_menu_owner: Option<WindowId>,
    /// 自绘托盘菜单窗最近一次指针逻辑坐标。
    tray_menu_pointer: Vec2,
    /// 托盘菜单窗是否需要重新渲染一帧（仅在首次打开、视觉变化或系统重绘时置位并在渲染后清零）。
    tray_menu_dirty: bool,
    /// 预热托盘菜单窗当前是否已完成显示与前置焦点切换。
    tray_menu_shown: bool,
    /// 最近一次同步到预热托盘菜单窗的物理弹窗矩形，用于去重定位与尺寸下发。
    tray_menu_last_rect: Option<ScreenRect>,
    /// 最近一次渲染托盘菜单时使用的主程序表面材质上下文，用于感知外观切换并触发重绘。
    tray_menu_last_surface_ctx: Option<unbound_widgets::SurfaceContext>,
    /// 按目标宿主 `WindowId` 1-to-1 索引的 Chrome 风格独立原生 DevTools 窗口表面表。
    devtools_windows: FxHashMap<WindowId, crate::devtools_window::DevToolsWindowSurface>,
    /// 独立 DevTools 原生窗口 ID 到目标宿主 `WindowId` 的反向索引表。
    devtools_window_to_target: FxHashMap<WindowId, WindowId>,
    /// 已向平台循环请求创建、等待 `window_created` 回调绑定的目标宿主 `WindowId` 队列。
    pending_devtools_creations: VecDeque<WindowId>,
    /// 多窗共享 GPU 设备丢失恢复熔断器（ADR-0069）。
    gpu_recovery_breaker: crate::crash::GpuRecoveryBreaker,
    /// 共享 GPU 恢复是否已触发不可恢复熔断（置位后严禁再调用 `vkCreateDevice`）。
    gpu_recovery_aborted: bool,
    /// 一旦发生共享 GPU 设备丢失，后续恢复会话强制降级视频上传为安全的 Tier 2 `AsyncStaging`。
    video_zero_copy_demoted: bool,
    /// 上次触发全局资源协调器空闲回收的单调时钟时刻（每秒低频轮询一次）。
    last_resource_reclaim_tick: Instant,
}

impl<A: Application> MultiWindowCoordinator<A> {
    /// 进程级资源空闲回收的低频触发间隔（1 秒）。
    const RESOURCE_IDLE_RECLAIM_INTERVAL: std::time::Duration = std::time::Duration::from_secs(1);

    /// 按低频节流触发进程级 [`crate::resource::ResourceRegistry`] 的空闲资源回收钩子。
    fn maybe_tick_resource_idle_reclaim(&mut self, now: Instant) {
        if now.saturating_duration_since(self.last_resource_reclaim_tick)
            >= Self::RESOURCE_IDLE_RECLAIM_INTERVAL
        {
            self.last_resource_reclaim_tick = now;
            crate::resource::ResourceRegistry::global().tick_idle_reclaim(now);
        }
    }

    /// 为指定窗口设置活跃的 2D 画布世界相机（供 `PassLayer::Canvas` 渲染通道使用）。
    pub fn set_window_canvas_camera(
        &mut self,
        id: WindowId,
        camera: Option<crate::CanvasCamera2D>,
    ) -> bool {
        if let Some(ctx) = self.registry.get_mut(id) {
            ctx.runtime.set_canvas_camera(camera);
            true
        } else {
            false
        }
    }

    /// 读取指定窗口当前活跃的 2D 画布世界相机配置。
    #[must_use]
    pub fn window_canvas_camera(&self, id: WindowId) -> Option<crate::CanvasCamera2D> {
        self.registry
            .get(id)
            .and_then(|ctx| ctx.runtime.canvas_camera())
    }

    /// 创建多窗口协调器并保存主窗口配置与窗口实例工厂（过渡兼容入口，默认 `DesktopApp`）。
    #[must_use]
    pub fn new<F>(primary_config: WindowConfig, factory: F) -> Self
    where
        F: MultiWindowFactory<A> + 'static,
    {
        Self::new_with_host(
            primary_config,
            crate::host_capabilities::HostCapabilities::desktop_app(),
            factory,
        )
    }

    /// 按显式主窗 [`crate::host_capabilities::HostCapabilities`] 创建多窗口协调器。
    #[must_use]
    pub fn new_with_host<F>(
        primary_config: WindowConfig,
        primary_host_capabilities: crate::host_capabilities::HostCapabilities,
        factory: F,
    ) -> Self
    where
        F: MultiWindowFactory<A> + 'static,
    {
        Self {
            registry: WindowRegistry::new(),
            shared_gpu: None,
            pending_windows: VecDeque::new(),
            pending_created_configs: VecDeque::new(),
            pending_window_close_requests: Vec::new(),
            deferred_window_closes: Vec::new(),
            pending_app_exit: false,
            window_acquire_strategy: WindowAcquireStrategy::default(),
            pending_popup_syncs: Vec::new(),
            pending_popup_closes: Vec::new(),
            native_popup_owners: FxHashMap::default(),
            floating_window_owners: FxHashMap::default(),
            floating_host: FloatingHost::with_current_platform(),
            focused_window_id: None,
            mru_window_order: Vec::new(),
            drag_probe: Arc::new(NativePlatformDragProbe),
            headless_work_areas: Vec::new(),
            pending_floating_live_syncs: FxHashMap::default(),
            pending_shield_syncs: FxHashMap::default(),
            pending_window_activations: Vec::new(),
            primary_config,
            primary_host_capabilities,
            factory: Box::new(factory),
            on_window_created: None,
            on_before_render: None,
            on_before_render_context: None,
            on_before_gpu_recovery: None,
            app_icon: primary_host_capabilities
                .default_window_icon
                .then(crate::icon::AppIcon::framework_default),
            primary_splash: crate::splash::SplashConfig::disabled(),
            primary_startup_handle: None,
            pipeline_cache_path: None,
            primary_deferred_show: false,
            startup_trace: crate::startup_trace::StartupTrace::disabled(),
            preloaded_gpu: None,
            preloaded_gpu_ready: None,
            preloaded_font_db: None,
            post_present_warmup_triggered: false,
            waker: None,
            theme_clock_epoch: Instant::now(),
            shared_theme_trigger: None,
            geometries_dirty: true,
            last_broadcast_geometries: None,
            geometry_broadcast_count: 0,
            drag_arbitrator: unbound_workspace::DragSessionArbitrator::new(),
            active_drag_hud: None,
            active_drag_composite: None,
            active_drag_proxy_content: None,
            active_drag_proxy_shared_snapshot: None,
            active_drag_proxy_source_snapshot: None,
            cross_drag_wake_count: 0,
            window_opacities: FxHashMap::default(),
            window_visual_stealth: FxHashMap::default(),
            window_click_through: FxHashMap::default(),
            tab_hover_timer: unbound_workspace::TabHoverActivateTimer::new(),
            #[cfg(feature = "control-plane")]
            control_config: ControlPlaneConfig::default(),
            #[cfg(feature = "control-plane")]
            control_gateway: None,
            #[cfg(feature = "control-plane")]
            control_handles: FxHashMap::default(),
            #[cfg(feature = "control-plane")]
            control_extension: None,
            #[cfg(feature = "control-plane")]
            control_custom_commands: Vec::new(),
            #[cfg(feature = "control-plane")]
            control_gateway_extension: None,
            tray_menu_host: TrayCustomMenuHost::new(),
            tray_menu_surface: None,
            tray_menu_owner: None,
            tray_menu_pointer: Vec2::ZERO,
            tray_menu_dirty: false,
            tray_menu_shown: false,
            tray_menu_last_rect: None,
            tray_menu_last_surface_ctx: None,
            devtools_windows: FxHashMap::default(),
            devtools_window_to_target: FxHashMap::default(),
            pending_devtools_creations: VecDeque::new(),
            gpu_recovery_breaker: crate::crash::GpuRecoveryBreaker::default(),
            gpu_recovery_aborted: false,
            video_zero_copy_demoted: false,
            last_resource_reclaim_tick: Instant::now(),
        }
    }

    /// 一次性接管 [`crate::startup_warmup::WindowedStartupWarmup`] 中的预热句柄与窗口策略结果，
    /// 同步回写 `primary_config` 的 `win32_no_redirection_bitmap` 与延迟显窗可见态，
    /// 确保原生建窗配置与协调器主窗 GPU 交换链策略严格一致。
    pub(crate) fn apply_startup_warmup(
        &mut self,
        warmup: crate::startup_warmup::WindowedStartupWarmup,
    ) {
        self.primary_config.win32_no_redirection_bitmap = warmup.win32_dcomp_window_enabled;
        if warmup.deferred_show {
            self.primary_config.visible = false;
        }
        self.primary_deferred_show = warmup.deferred_show;
        self.startup_trace = warmup.startup_trace;
        self.preloaded_gpu = warmup.preloaded_gpu;
        self.preloaded_gpu_ready = warmup.preloaded_gpu_ready;
        self.preloaded_font_db = warmup.preloaded_font_db;
    }

    /// 绑定每个原生窗口创建完成后的回调钩子（例如挂载系统托盘）。
    #[must_use]
    pub fn with_on_window_created(
        mut self,
        hook: impl FnMut(WindowId, &NativeWindow) + 'static,
    ) -> Self {
        self.on_window_created = Some(Box::new(hook));
        self
    }

    /// 绑定每扇窗口在视图构建与 GPU 绘制前的回调钩子。
    #[must_use]
    pub fn with_on_before_render(
        mut self,
        hook: impl FnMut(WindowId, &mut AppRuntime<A>) -> DirtyFlags + 'static,
    ) -> Self {
        self.on_before_render = Some(Box::new(hook));
        self
    }

    /// 运行期替换每扇窗口的渲染前回调钩子。
    pub fn set_on_before_render(
        &mut self,
        hook: impl FnMut(WindowId, &mut AppRuntime<A>) -> DirtyFlags + 'static,
    ) {
        self.on_before_render = Some(Box::new(hook));
    }

    /// 绑定携带受管离屏快照宿主的帧前上下文回调钩子（ADR-0117）。
    #[must_use]
    pub fn with_on_before_render_context(
        mut self,
        hook: impl FnMut(WindowId, &mut crate::BeforeRenderContext<'_, A>) -> DirtyFlags + 'static,
    ) -> Self {
        self.on_before_render_context = Some(Box::new(hook));
        self
    }

    /// 运行期替换携带受管离屏快照宿主的帧前上下文回调钩子。
    pub fn set_on_before_render_context(
        &mut self,
        hook: impl FnMut(WindowId, &mut crate::BeforeRenderContext<'_, A>) -> DirtyFlags + 'static,
    ) {
        self.on_before_render_context = Some(Box::new(hook));
    }

    /// 绑定共享 GPU 设备丢失前的预清理回调钩子。
    #[must_use]
    pub fn with_on_before_gpu_recovery(mut self, hook: impl FnMut() + 'static) -> Self {
        self.on_before_gpu_recovery = Some(Box::new(hook));
        self
    }

    /// 运行期替换共享 GPU 设备丢失前的预清理回调钩子。
    pub fn set_on_before_gpu_recovery(&mut self, hook: impl FnMut() + 'static) {
        self.on_before_gpu_recovery = Some(Box::new(hook));
    }

    /// 覆盖多窗口控制面网关启动配置。
    #[cfg(feature = "control-plane")]
    #[must_use]
    pub fn with_control_plane_config(mut self, config: ControlPlaneConfig) -> Self {
        self.control_config = config;
        self
    }

    /// 注册多窗口共享的 `app.*` 控制面扩展处理器。
    #[cfg(feature = "control-plane")]
    #[must_use]
    pub fn with_control_extension(
        mut self,
        handler: impl FnMut(
            &mut AppRuntime<A>,
            &str,
            serde_json::Value,
        ) -> Result<serde_json::Value, String>
        + Send
        + 'static,
    ) -> Self {
        self.control_extension = Some(Box::new(handler));
        self
    }

    /// 注册应用级自定义控制面业务命令元信息（网关启动后自动写入 `ControlPlaneGateway`）。
    #[cfg(feature = "control-plane")]
    #[must_use]
    pub fn with_custom_commands(mut self, commands: Vec<ControlCommandSpec>) -> Self {
        self.control_custom_commands = commands;
        self
    }

    /// 绑定并发无锁的后台网关扩展处理器（网关启动后自动绑定到 `ControlPlaneGateway`）。
    #[cfg(feature = "control-plane")]
    #[must_use]
    pub fn with_gateway_extension(mut self, extension: GatewayExtensionCallback) -> Self {
        self.control_gateway_extension = Some(extension);
        self
    }

    /// 确保多窗口控制面网关按策略启动并注册指定窗口。
    #[cfg(feature = "control-plane")]
    pub fn register_control_window(
        &mut self,
        id: WindowId,
        title: &str,
        is_main: bool,
        is_focused: bool,
        width: u32,
        height: u32,
    ) {
        if self.control_gateway.is_none() {
            if let Ok(Some(gw)) = ControlPlaneGateway::start_if_enabled(self.control_config.clone())
            {
                if let Some(ref waker) = self.waker {
                    gw.set_waker(Arc::clone(waker));
                }
                if !self.control_custom_commands.is_empty() {
                    gw.register_custom_commands(self.control_custom_commands.clone());
                }
                if let Some(ref ext) = self.control_gateway_extension {
                    gw.set_gateway_extension(Arc::clone(ext));
                }
                self.control_gateway = Some(gw);
            }
        }
        if let Some(ref gw) = self.control_gateway {
            let handle = gw.register_window(WindowSummary {
                id: id.0,
                title: title.to_owned(),
                is_main,
                is_focused,
                width,
                height,
            });
            self.control_handles.insert(id, handle);
        }
    }

    /// 排空指定窗口的控制面请求；启用 `offscreen` 特性时提供不依赖交换链的按需离屏截图回调。
    #[cfg(feature = "control-plane")]
    pub fn drain_control_window(&mut self, id: WindowId) {
        let Some(handle) = self.control_handles.get(&id) else {
            return;
        };
        let Some(ctx) = self.registry.get_mut(id) else {
            return;
        };
        let mut step_repro = Vec::new();
        let swapchain_meta = ctx
            .swapchain
            .as_ref()
            .map(Swapchain::vram_meta)
            .unwrap_or_default();
        let mut hooks = crate::window_runner::RendererControlHooks {
            renderer: &mut ctx.renderer,
            swapchain_meta,
            #[cfg(feature = "offscreen")]
            scene_generation: &mut ctx.scene_generation,
            #[cfg(feature = "offscreen")]
            fallback_size: ctx.committed_request,
            #[cfg(feature = "offscreen")]
            clear_alpha: ctx.appearance.applied_clear_alpha(),
        };
        handle.drain_with_hooks(
            &mut ctx.runtime,
            id.0,
            self.control_extension.as_mut(),
            Some(&mut hooks),
            Some(&mut step_repro),
        );
        if let Some(ref gw) = self.control_gateway {
            gw.record_repro_steps(step_repro);
        }
    }

    /// 返回当前多窗口共享的控制面网关（若已启用）。
    #[cfg(feature = "control-plane")]
    #[must_use]
    pub fn control_gateway(&self) -> Option<&ControlPlaneGateway> {
        self.control_gateway.as_ref()
    }

    fn invoke_before_render(
        hook: &mut Option<BeforeRenderHook<A>>,
        context_hook: &mut Option<BeforeRenderContextHook<A>>,
        id: WindowId,
        ctx: &mut WindowContext<A>,
    ) -> DirtyFlags {
        let mut dirty = DirtyFlags::NONE;
        if let Some(callback) = hook.as_mut() {
            let d = callback(id, &mut ctx.runtime);
            if d != DirtyFlags::NONE {
                ctx.runtime.mark(d);
                dirty |= d;
            }
        }
        if let Some(callback) = context_hook.as_mut() {
            let has_gpu = ctx.renderer.is_some();
            let mut render_ctx = crate::BeforeRenderContext::new(&mut ctx.runtime, has_gpu);
            let d = callback(id, &mut render_ctx);
            if d != DirtyFlags::NONE {
                ctx.runtime.mark(d);
                dirty |= d;
            }
        }
        let _ = ctx.runtime.sync_snapshot_cache_pool();
        dirty
    }

    /// 在无头模式下为指定窗口执行单帧渲染前钩子与运行时推进。
    ///
    /// 执行顺序与原生事件循环保持一致：检查暂停节流 → 调用 `on_before_render` 并合并
    /// [`DirtyFlags`] → 执行 `runtime.tick(dt)` 与 `runtime.step_logic_frame(0.0)`。
    /// 若窗口不存在或当前处于暂停节流态，返回 `None`。
    pub fn step_headless_frame(
        &mut self,
        id: WindowId,
        dt: f32,
    ) -> Option<(DirtyFlags, crate::FrameReport)> {
        #[cfg(feature = "control-plane")]
        self.drain_control_window(id);
        let ctx = self.registry.get_mut(id)?;
        if ctx.should_skip_frame_for_throttle() {
            return None;
        }
        let before_render_dirty = Self::invoke_before_render(
            &mut self.on_before_render,
            &mut self.on_before_render_context,
            id,
            ctx,
        );

        let prev_accepts = ctx.runtime.runtime_accepts_dock_drop();
        let _ = ctx.runtime.tick(dt);
        // 使用无 GPU 消费方的逻辑帧推进，将字形/图标/纹理上传批次暂存至 `deferred_*`，
        // 避免随后离屏 `render_window` 调用 `runtime.frame(0.0)` 时因图集脏块已被吞掉而缺字。
        let mut report = ctx.runtime.step_logic_frame(0.0);
        if !report.atlas_uploads.is_empty() {
            let uploads = core::mem::take(&mut report.atlas_uploads);
            ctx.runtime.requeue_atlas_uploads(uploads);
        }
        let now_accepts = ctx.runtime.runtime_accepts_dock_drop();
        if now_accepts != prev_accepts {
            self.geometries_dirty = true;
        }
        Some((before_render_dirty, report))
    }

    /// 借用多窗口注册表。
    #[must_use]
    pub fn registry(&self) -> &WindowRegistry<Box<WindowContext<A>>> {
        &self.registry
    }

    /// 可变借用多窗口注册表。
    pub fn registry_mut(&mut self) -> &mut WindowRegistry<Box<WindowContext<A>>> {
        &mut self.registry
    }

    /// 返回当前已初始化的共享 [`Arc<Gpu>`] 设备句柄（若已创建）。
    #[must_use]
    pub fn shared_gpu(&self) -> Option<Arc<Gpu>> {
        self.shared_gpu.as_ref().map(Arc::clone)
    }

    /// 分配一个单调递增且全局唯一的 [`WindowLaunchToken`]。
    #[must_use]
    pub fn allocate_launch_token(&mut self) -> WindowLaunchToken {
        WindowLaunchToken::next()
    }

    /// 返回当前协调器采用的辅助窗口获取策略（默认 [`WindowAcquireStrategy::OnDemand`]）。
    #[must_use]
    pub const fn window_acquire_strategy(&self) -> WindowAcquireStrategy {
        self.window_acquire_strategy
    }

    /// 链式配置辅助窗口获取策略。
    #[must_use]
    pub const fn with_window_acquire_strategy(mut self, strategy: WindowAcquireStrategy) -> Self {
        self.window_acquire_strategy = strategy;
        self
    }

    /// 运行期更新辅助窗口获取策略。
    pub fn set_window_acquire_strategy(&mut self, strategy: WindowAcquireStrategy) {
        self.window_acquire_strategy = strategy;
    }

    /// 返回主窗口绑定的默认宿主能力集。
    #[must_use]
    pub const fn primary_host_capabilities(&self) -> crate::host_capabilities::HostCapabilities {
        self.primary_host_capabilities
    }

    /// 查询指定窗口绑定的宿主能力集。
    #[must_use]
    pub fn window_host_capabilities(
        &self,
        id: WindowId,
    ) -> Option<crate::host_capabilities::HostCapabilities> {
        self.registry
            .get(id)
            .map(|ctx| *ctx.runtime.host_capabilities())
    }

    /// 查询指定窗口绑定的宿主预设档位。
    #[must_use]
    pub fn window_host_profile(
        &self,
        id: WindowId,
    ) -> Option<crate::host_capabilities::HostProfile> {
        self.registry.get(id).map(|ctx| ctx.runtime.host_profile())
    }

    /// 查询指定窗口是否持有待下发的应用图标。
    #[must_use]
    pub fn window_has_app_icon(&self, id: WindowId) -> Option<bool> {
        self.registry.get(id).map(|ctx| ctx.app_icon.is_some())
    }

    /// 返回当前已注册窗口中是否存在任意启用了跨窗停靠能力的窗口。
    #[must_use]
    pub fn has_any_cross_window_docking_window(&self) -> bool {
        self.registry.iter().any(|slot| {
            self.registry
                .get(slot.id)
                .is_some_and(|ctx| ctx.runtime.host_capabilities().cross_window_docking)
        })
    }

    /// 按单窗粒度解析目标窗口的最终宿主能力集与窗口图标。
    fn resolve_window_host_capabilities(
        &self,
        id: WindowId,
        config: &WindowConfig,
        explicit_override: Option<crate::host_capabilities::HostCapabilities>,
    ) -> crate::host_capabilities::HostCapabilities {
        explicit_override
            .or_else(|| self.factory.host_capabilities(id, config))
            .unwrap_or(self.primary_host_capabilities)
    }

    fn resolve_window_app_icon(
        &self,
        host_capabilities: crate::host_capabilities::HostCapabilities,
    ) -> Option<crate::icon::AppIcon> {
        if let Some(ref icon) = self.app_icon {
            return Some(icon.clone());
        }
        host_capabilities
            .default_window_icon
            .then(crate::icon::AppIcon::framework_default)
    }

    /// 将新窗口打开请求压入待建窗队列（完整尊重调用方 `decorations`，若未显式设置令牌则自动分配 [`WindowLaunchToken`]）。
    pub fn queue_window(&mut self, mut config: WindowConfig) {
        let _ = ensure_launch_token(&mut config);
        self.pending_windows
            .push_back(PendingWindowRequest::plain(config));
    }

    /// 按显式单窗 [`crate::host_capabilities::HostCapabilities`] 将新窗口打开请求压入待建窗队列。
    pub fn queue_window_with_host(
        &mut self,
        mut config: WindowConfig,
        host_capabilities: crate::host_capabilities::HostCapabilities,
    ) {
        config = host_capabilities.apply_to_window_config(config);
        let _ = ensure_launch_token(&mut config);
        self.pending_windows
            .push_back(PendingWindowRequest::plain_with_host(
                config,
                host_capabilities,
            ));
    }

    /// 按 [`WindowLaunchToken`] 从待建窗队列中精确取出对应配置并转入待完成表。
    pub fn take_pending_window_by_token(
        &mut self,
        token: WindowLaunchToken,
    ) -> Option<WindowConfig> {
        let idx = self
            .pending_windows
            .iter()
            .position(|req| req.config.launch_token == Some(token))?;
        let req = self.pending_windows.remove(idx)?;
        let config = req.config.clone();
        self.pending_created_configs.push_back(req);
        Some(config)
    }

    /// 按 [`WindowLaunchToken`] 从已派发待完成表中精确匹配并取出建窗配置。
    pub fn take_created_config_by_token(
        &mut self,
        token: WindowLaunchToken,
    ) -> Option<WindowConfig> {
        let idx = self
            .pending_created_configs
            .iter()
            .position(|req| req.config.launch_token == Some(token))?;
        self.pending_created_configs
            .remove(idx)
            .map(|req| req.config)
    }

    /// 无头模式下按 [`WindowLaunchToken`] 精确匹配建窗载荷并完成窗口注册与发起方回调通知。
    pub fn register_headless_window_by_token(
        &mut self,
        id: WindowId,
        token: WindowLaunchToken,
    ) -> Option<WindowConfig> {
        let idx = self
            .pending_created_configs
            .iter()
            .position(|req| req.config.launch_token == Some(token))?;
        let req = self.pending_created_configs.remove(idx)?;
        let config = req.config.clone();
        if let Some(host_caps) = req.host_capabilities {
            self.register_headless_window_with_host(id, req.config, host_caps);
        } else {
            self.register_headless_window(id, req.config);
        }
        if let Some((requester_id, tag)) = req.floating_origin {
            if self.registry.get(id).is_some() {
                self.floating_window_owners.insert(id, requester_id);
                if let Some(requester_ctx) = self.registry.get_mut(requester_id) {
                    let _ = requester_ctx
                        .runtime
                        .dispatch(crate::AppEvent::FloatingWindowCreated { tag, id });
                    requester_ctx.note_pending_pacer_activity();
                }
            }
        }
        Some(config)
    }

    /// 预约在当前回调栈外、事件循环帧尾异步销毁指定辅助窗口（去重入队，绝不重入销毁）。
    ///
    /// 返回 `true` 表示首次加入延迟销毁队列，`false` 表示该窗口已在队列中。
    pub fn schedule_deferred_window_close(&mut self, window_id: WindowId) -> bool {
        if self.deferred_window_closes.contains(&window_id) {
            return false;
        }
        self.deferred_window_closes.push(window_id);
        true
    }

    /// 返回当前是否存在待帧尾异步销毁的窗口。
    #[must_use]
    pub fn has_deferred_window_closes(&self) -> bool {
        !self.deferred_window_closes.is_empty()
    }

    /// 返回当前帧尾异步销毁队列中的窗口数量。
    #[must_use]
    pub fn deferred_window_close_count(&self) -> usize {
        self.deferred_window_closes.len()
    }

    /// 标记协调器请求进程级退出（供工作区宿主等外部协调方透传 [`WindowCommand::ExitApp`]）。
    pub fn request_app_exit(&mut self) {
        self.pending_app_exit = true;
    }

    /// 返回协调器是否已收到进程级退出请求。
    #[must_use]
    pub fn is_app_exit_requested(&self) -> bool {
        self.pending_app_exit
    }

    /// 按“非主窗先、主窗最后”收集当前注册表中全部仍存活窗口的 ID 列表。
    fn window_ids_non_primary_first(&self) -> Vec<WindowId> {
        let primary_id = self.registry.primary();
        let mut order: Vec<WindowId> = self
            .registry
            .iter()
            .map(|slot| slot.id)
            .filter(|&id| Some(id) != primary_id)
            .collect();
        if let Some(pid) = primary_id {
            if self.registry.get(pid).is_some() {
                order.push(pid);
            }
        }
        order
    }

    /// 按“非主窗先、主窗最后”对全部仍存活窗口各触发恰好一次 [`Application::on_app_exit`]（幂等防重入）。
    fn invoke_all_on_app_exit(&mut self) {
        for id in self.window_ids_non_primary_first() {
            if let Some(ctx) = self.registry.get_mut(id) {
                ctx.runtime.invoke_on_app_exit();
            }
        }
    }

    /// 实时路径执行进程退出前收尾：触发全窗 `on_app_exit`、清空待建窗队列并返回 [`Flow::Exit`]。
    fn prepare_app_exit_live(&mut self) -> Flow {
        self.pending_app_exit = true;
        self.invoke_all_on_app_exit();
        self.pending_windows.clear();
        self.pending_devtools_creations.clear();
        Flow::Exit
    }

    /// 无头路径执行进程退出：先按“非主窗先、主窗最后”触发全窗 `on_app_exit`，再即时清空注册表全部剩余窗口。
    fn exit_app_headless(&mut self) -> Vec<WindowId> {
        self.pending_app_exit = true;
        self.invoke_all_on_app_exit();
        self.pending_windows.clear();
        self.pending_devtools_creations.clear();
        self.deferred_window_closes.clear();

        let order = self.window_ids_non_primary_first();

        let mut closed = Vec::with_capacity(order.len());
        for id in order {
            if self.close_window(id) {
                self.pending_window_close_requests.push(id);
                closed.push(id);
            }
        }
        let leftover: Vec<WindowId> = self.registry.iter().map(|slot| slot.id).collect();
        for id in leftover {
            if self.close_window(id) {
                self.pending_window_close_requests.push(id);
                closed.push(id);
            }
        }
        closed
    }

    /// 在事件循环帧尾安全排空并销毁所有已预约关闭的窗口，返回本次实际关闭的窗口 ID 列表。
    pub fn drain_deferred_window_closes(&mut self) -> Vec<WindowId> {
        if self.pending_app_exit {
            return self.exit_app_headless();
        }
        if self.deferred_window_closes.is_empty() {
            return Vec::new();
        }
        let queued = core::mem::take(&mut self.deferred_window_closes);
        let mut closed = Vec::with_capacity(queued.len());
        for window_id in queued {
            if self.close_window(window_id) {
                self.pending_window_close_requests.push(window_id);
                closed.push(window_id);
            }
        }
        closed
    }

    fn default_fallback_work_area() -> MonitorWorkArea {
        MonitorWorkArea {
            monitor_bounds: ScreenRect::new(0, 0, 1920, 1080),
            work_area: ScreenRect::new(0, 0, 1920, 1040),
            scale_factor: 1.0,
            is_primary: true,
        }
    }

    fn select_work_area_for_rect(&self, desired: ScreenRect) -> MonitorWorkArea {
        if self.headless_work_areas.is_empty() {
            return Self::default_fallback_work_area();
        }
        let cx = i64::from(desired.x) + i64::from(desired.width) / 2;
        let cy = i64::from(desired.y) + i64::from(desired.height) / 2;
        if let Some(hit) = self.headless_work_areas.iter().find(|m| {
            let b = m.monitor_bounds;
            cx >= i64::from(b.x)
                && cx < i64::from(b.x) + i64::from(b.width)
                && cy >= i64::from(b.y)
                && cy < i64::from(b.y) + i64::from(b.height)
        }) {
            return *hit;
        }
        // 中心点越出所有显示器时，优先选择距离最近的显示器，避免辅屏越界被弹回主屏。
        *self
            .headless_work_areas
            .iter()
            .min_by_key(|m| {
                let b = m.monitor_bounds;
                let min_x = i64::from(b.x);
                let max_x = min_x + i64::from(b.width.max(1)) - 1;
                let min_y = i64::from(b.y);
                let max_y = min_y + i64::from(b.height.max(1)) - 1;
                let dx = if cx < min_x {
                    min_x - cx
                } else if cx > max_x {
                    cx - max_x
                } else {
                    0
                };
                let dy = if cy < min_y {
                    min_y - cy
                } else if cy > max_y {
                    cy - max_y
                } else {
                    0
                };
                dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
            })
            .unwrap_or(&self.headless_work_areas[0])
    }

    fn resolve_open_floating_config(
        &self,
        mut config: WindowConfig,
        placement: Option<FloatingPlacementStrategy>,
    ) -> WindowConfig {
        config.decorations = false;
        config.surface_alpha = SurfaceAlpha::PreMultiplied;
        if let Some(strategy) = placement {
            let target_rect = match strategy {
                FloatingPlacementStrategy::CursorMonitorAvoid { cursor, size, .. } => {
                    ScreenRect::new(cursor.0, cursor.1, size.0, size.1)
                }
                FloatingPlacementStrategy::AnchorRectAvoid { anchor, .. } => anchor,
                FloatingPlacementStrategy::EdgeSnap { desired, .. } => desired,
            };
            let area = self.select_work_area_for_rect(target_rect);
            let rect = resolve_floating_placement(&strategy, area.work_area);
            let scale = if area.scale_factor.is_finite() && area.scale_factor > 0.0 {
                area.scale_factor
            } else {
                1.0
            };
            config.position = WindowPosition::Physical {
                x: rect.x,
                y: rect.y,
            };
            // `WindowConfig.width/height` 为逻辑尺寸；由物理工作区解析得到的 `rect` 需除以 `scale_factor`，
            // 避免在 `resolve_window_placement` 中被二次乘以 `monitor_scale`。
            config.width = (f64::from(rect.width.max(1)) / scale).round().max(1.0) as u32;
            config.height = (f64::from(rect.height.max(1)) / scale).round().max(1.0) as u32;
        }
        config
    }

    fn initial_rect_from_config(config: &WindowConfig) -> ScreenRect {
        match config.position {
            WindowPosition::Physical { x, y } | WindowPosition::Logical { x, y } => {
                ScreenRect::new(x, y, config.width.max(1), config.height.max(1))
            }
            _ => ScreenRect::new(0, 0, config.width.max(1), config.height.max(1)),
        }
    }

    fn is_window_no_activate(&self, id: WindowId) -> bool {
        if let Some(state) = self.floating_host.get(id) {
            return state.effective_policy.no_activate;
        }
        self.registry.get(id).is_some_and(|ctx| {
            ctx.config.role != WindowRole::Standard && ctx.config.floating_policy.no_activate
        })
    }

    /// 无头注册一个窗口上下文（主要用于无头多窗口测试与集成验证）。
    pub fn register_headless_window(&mut self, id: WindowId, config: WindowConfig) {
        let host_caps = self.resolve_window_host_capabilities(id, &config, None);
        self.register_headless_window_with_host(id, config, host_caps);
    }

    /// 按显式单窗 [`crate::host_capabilities::HostCapabilities`] 无头注册一个窗口上下文。
    pub fn register_headless_window_with_host(
        &mut self,
        id: WindowId,
        config: WindowConfig,
        host_capabilities: crate::host_capabilities::HostCapabilities,
    ) {
        if config.role != WindowRole::Standard {
            self.register_headless_floating_window(id, config);
            return;
        }
        let config = host_capabilities.apply_to_window_config(config);
        let app = self.factory.create(id, &config);
        let mut ctx =
            WindowContext::new_boxed_with_host_capabilities(app, &config, host_capabilities);
        ctx.app_icon = self.resolve_window_app_icon(host_capabilities);
        if let Some(waker) = &self.waker {
            ctx.runtime
                .set_waker(Arc::new(SignalWaker(Arc::clone(waker))));
        }
        let visible = config.visible;
        ctx.runtime.sync_supports_global_window_positioning(
            self.floating_host
                .capabilities()
                .supports_global_positioning,
        );
        ctx.runtime
            .set_window_screen_origin(ctx.screen_origin(), id);
        let _ = self.registry.insert(id, ctx);
        self.registry.set_visible(id, visible);
        if visible {
            self.record_window_activated(id);
        }
        if self.focused_window_id.is_none() && visible {
            self.focused_window_id = Some(id);
        }
        self.sync_all_window_geometries_to_runtimes();
    }

    /// 无头注册一个幽灵窗或悬浮浮岛上下文（含策略、初始外框与焦点隔离初始化）。
    pub fn register_headless_floating_window(&mut self, id: WindowId, mut config: WindowConfig) {
        config.decorations = false;
        config.surface_alpha = SurfaceAlpha::PreMultiplied;
        let mut outer_rect = Self::initial_rect_from_config(&config);
        if self
            .floating_host
            .capabilities()
            .supports_global_positioning
            && !self.headless_work_areas.is_empty()
        {
            let area = self.select_work_area_for_rect(outer_rect);
            outer_rect = clamp_rect_to_work_area(outer_rect, area.work_area);
        }
        let role = config.role;
        let policy = config.floating_policy;
        let visible = config.visible;

        let app = self.factory.create(id, &config);
        let mut ctx = WindowContext::new_boxed(app, &config);
        ctx.set_screen_origin((outer_rect.x, outer_rect.y));
        ctx.set_outer_bounds(outer_rect);
        ctx.runtime.sync_supports_global_window_positioning(
            self.floating_host
                .capabilities()
                .supports_global_positioning,
        );
        ctx.runtime
            .set_window_screen_origin((outer_rect.x, outer_rect.y), id);
        if let Some(waker) = &self.waker {
            ctx.runtime
                .set_waker(Arc::new(SignalWaker(Arc::clone(waker))));
        }
        let _ = self.registry.insert(id, ctx);
        self.registry.set_visible(id, visible);
        let state = self
            .floating_host
            .register(id, role, policy, outer_rect, visible);
        let state_no_activate = state.effective_policy.no_activate;
        if self
            .floating_host
            .drag_proxy()
            .is_some_and(|proxy| matches_pending_drag_proxy(&config, proxy))
            && self.floating_host.bind_drag_proxy_window(id)
        {
            if let Some(proxy) = self.floating_host.drag_proxy().cloned() {
                self.registry.set_visible(id, proxy.visible);
                if let Some(bound_ctx) = self.registry.get_mut(id) {
                    bound_ctx.config.title = proxy.title.clone();
                    bound_ctx.config.ghost_purpose = Some(proxy.purpose);
                    bound_ctx.config.floating_policy.ghost_purpose = Some(proxy.purpose);
                    bound_ctx.set_screen_origin((proxy.outer_rect.x, proxy.outer_rect.y));
                    bound_ctx.set_outer_bounds(proxy.outer_rect);
                }
                if proxy.purpose == GhostPurpose::DragProxy {
                    self.push_drag_proxy_content_to_window(id);
                }
            }
        }
        // 绝不将 Ghost 提升为主窗口；若当前主窗口是非 Standard，则尝试保持首个 Standard 为主窗口。
        if let Some(primary) = self.registry.primary() {
            if primary == id && role == WindowRole::Ghost {
                let std_id = self
                    .registry
                    .iter()
                    .find(|s| s.context.config.role == WindowRole::Standard)
                    .map(|s| s.id);
                if let Some(std_id) = std_id {
                    let _ = self.registry.set_primary(std_id);
                }
            }
        }
        if !state_no_activate && visible && self.focused_window_id.is_none() {
            self.focused_window_id = Some(id);
        }
        self.sync_all_window_geometries_to_runtimes();
    }

    /// 无头模拟窗口焦点事件，验证 `no_activate` 浮窗绝不抢占宿主焦点。
    pub fn simulate_window_focus_event(&mut self, id: WindowId, focused: bool) {
        if self.is_window_no_activate(id) {
            if let Some(ctx) = self.registry.get_mut(id) {
                let _ = ctx.runtime.set_window_focused(false);
            }
            return;
        }
        if focused {
            self.focused_window_id = Some(id);
            self.record_window_activated(id);
        } else if self.focused_window_id == Some(id) {
            self.focused_window_id = None;
        }
        if let Some(ctx) = self.registry.get_mut(id) {
            ctx.set_pacer_focused(focused);
            let _ = ctx.runtime.set_window_focused(focused);
        }
    }

    /// 查询指定窗口的角色。
    #[must_use]
    pub fn window_role(&self, id: WindowId) -> Option<WindowRole> {
        self.floating_host
            .get(id)
            .map(|s| s.role)
            .or_else(|| self.registry.get(id).map(|c| c.config.role))
    }

    /// 查询指定幽灵窗口的语义用途标识（非幽灵窗或未指定用途返回 `None`）。
    #[must_use]
    pub fn ghost_purpose(&self, id: WindowId) -> Option<GhostPurpose> {
        if let Some(state) = self.floating_host.get(id) {
            if let Some(purpose) = state.ghost_purpose() {
                return Some(purpose);
            }
        }
        self.registry.get(id).and_then(|c| {
            (c.config.role == WindowRole::Ghost)
                .then(|| {
                    c.config
                        .ghost_purpose
                        .or(c.config.floating_policy.ghost_purpose)
                })
                .flatten()
        })
    }

    /// 返回当前已注册且归属指定 [`GhostPurpose`] 的全部幽灵窗 ID。
    #[must_use]
    pub fn ghosts_by_purpose(&self, purpose: GhostPurpose) -> Vec<WindowId> {
        self.floating_host.ghosts_with_purpose(purpose)
    }

    /// 查询指定窗口当前是否处于系统级真全屏状态。
    #[must_use]
    pub fn is_fullscreen(&self, id: WindowId) -> bool {
        self.registry
            .get(id)
            .is_some_and(|ctx| ctx.runtime.is_fullscreen())
    }

    /// 切换指定窗口的系统级真全屏状态，并排入待同步的跨窗口热更新队列。
    pub fn set_fullscreen(&mut self, id: WindowId, fullscreen: bool) -> bool {
        let Some(target_ctx) = self.registry.get_mut(id) else {
            return false;
        };
        let changed = target_ctx.runtime.is_fullscreen() != fullscreen;
        target_ctx.runtime.sync_window_fullscreen(fullscreen);
        let sync = self.pending_floating_live_syncs.entry(id).or_default();
        sync.fullscreen = Some(fullscreen);
        if changed {
            self.geometries_dirty = true;
        }
        true
    }

    /// 查询指定窗口当前是否显式允许作为跨窗停靠拖拽的落点目标。
    #[must_use]
    pub fn dock_drop_enabled(&self, id: WindowId) -> bool {
        self.registry
            .get(id)
            .is_some_and(|ctx| ctx.runtime.dock_drop_enabled())
    }

    /// 设置指定窗口是否显式允许作为跨窗停靠拖拽的落点目标，并在状态变化时标脏几何快照。
    pub fn set_dock_drop_enabled(&mut self, id: WindowId, enabled: bool) -> bool {
        let Some(target_ctx) = self.registry.get_mut(id) else {
            return false;
        };
        let changed = target_ctx.runtime.dock_drop_enabled() != enabled;
        target_ctx.runtime.set_dock_drop_enabled(enabled);
        if changed {
            self.geometries_dirty = true;
        }
        true
    }

    /// 查询指定窗口当前是否满足有效跨窗停靠准入条件（单一真源）。
    #[must_use]
    pub fn accepts_dock_drop(&self, id: WindowId) -> bool {
        self.registry
            .iter()
            .find(|slot| slot.id == id)
            .is_some_and(|slot| self.effective_accepts_dock_drop(slot))
    }

    /// 查询指定浮窗当前生效的策略。
    #[must_use]
    pub fn floating_policy(&self, id: WindowId) -> Option<FloatingWindowPolicy> {
        self.floating_host
            .get(id)
            .map(|s| s.effective_policy)
            .or_else(|| self.registry.get(id).map(|c| c.config.floating_policy))
    }

    /// 查询指定浮窗当前记录的屏幕物理外框矩形。
    #[must_use]
    pub fn window_outer_rect(&self, id: WindowId) -> Option<ScreenRect> {
        self.floating_host
            .get(id)
            .map(|s| s.outer_rect)
            .or_else(|| self.registry.get(id).map(|ctx| ctx.outer_bounds()))
    }

    /// Returns the outer top-left position of the given window in physical screen coordinates.
    #[must_use]
    pub fn outer_position(&self, id: WindowId) -> Option<(i32, i32)> {
        self.outer_bounds(id).map(|rect| (rect.x, rect.y))
    }

    /// Returns the outer frame bounds of the given window in physical screen coordinates.
    #[must_use]
    pub fn outer_bounds(&self, id: WindowId) -> Option<ScreenRect> {
        self.window_outer_rect(id)
    }

    /// 查询指定窗口当前是否处于最大化状态。
    #[must_use]
    pub fn is_maximized(&self, id: WindowId) -> bool {
        self.registry
            .get(id)
            .is_some_and(|ctx| ctx.runtime.is_maximized())
    }

    /// 查询指定窗口在非最大化普通状态下的物理外框矩形。
    #[must_use]
    pub fn window_normal_bounds(&self, id: WindowId) -> Option<ScreenRect> {
        self.registry.get(id).and_then(|ctx| ctx.normal_bounds())
    }

    /// 查询指定窗口当前生效的最小逻辑尺寸约束。
    #[must_use]
    pub fn window_min_size(&self, id: WindowId) -> Option<(u32, u32)> {
        self.registry.get(id).map(|ctx| ctx.min_size())
    }

    /// 查询指定窗口当前生效的最大逻辑尺寸约束（`None` 表示对应轴无限制）。
    #[must_use]
    pub fn window_max_size(&self, id: WindowId) -> Option<(Option<u32>, Option<u32>)> {
        self.registry.get(id).map(|ctx| ctx.max_size())
    }

    /// Returns physical screen geometry snapshots for all registered windows in this process.
    #[must_use]
    pub fn all_window_geometries(&self) -> Vec<WindowGeometry> {
        self.registry
            .iter()
            .map(|slot| {
                let floating = self.floating_host.get(slot.id);
                let role = floating.map_or(slot.context.config.role, |s| s.role);
                let outer_bounds = floating
                    .map(|s| s.outer_rect)
                    .unwrap_or_else(|| slot.context.outer_bounds());
                let visible = floating.map_or(slot.visible, |s| s.visible);
                let stealth = self
                    .window_visual_stealth
                    .get(&slot.id)
                    .copied()
                    .unwrap_or(false);
                let targeted_click_through = self
                    .window_click_through
                    .get(&slot.id)
                    .copied()
                    .unwrap_or(false);
                let click_through = stealth
                    || targeted_click_through
                    || floating.map_or(slot.context.config.floating_policy.click_through, |s| {
                        s.effective_policy.click_through
                    });
                WindowGeometry {
                    id: slot.id,
                    role,
                    outer_position: (outer_bounds.x, outer_bounds.y),
                    outer_bounds,
                    client_origin: slot.context.screen_origin(),
                    effective_scale: slot.context.runtime.context().effective_scale(),
                    visible,
                    click_through,
                    accepts_dock_drop: self.effective_accepts_dock_drop(slot),
                }
            })
            .collect()
    }

    /// Hit-tests all visible, non-click-through windows at physical screen coordinates, preferring the focused window.
    #[must_use]
    pub fn window_at_screen_pos(&self, screen_x: i32, screen_y: i32) -> Option<WindowId> {
        let geometries = self.all_window_geometries();
        if let Some(focused) = self.focused_window_id {
            if let Some(hit) = geometries.iter().find(|geom| {
                geom.id == focused
                    && geom.visible
                    && !geom.click_through
                    && geom.contains_screen_pos(screen_x, screen_y)
            }) {
                return Some(hit.id);
            }
        }
        geometries
            .iter()
            .find(|geom| {
                geom.visible && !geom.click_through && geom.contains_screen_pos(screen_x, screen_y)
            })
            .map(|geom| geom.id)
    }

    /// 标记多窗几何快照已脏，待下次同步时向各窗口运行时广播。
    pub fn mark_geometries_dirty(&mut self) {
        self.geometries_dirty = true;
    }

    /// 返回累计实际向全窗运行时广播几何快照的次数。
    #[must_use]
    pub const fn geometry_broadcast_count(&self) -> u64 {
        self.geometry_broadcast_count
    }

    /// 仅在几何脏标记置位时执行全窗几何广播，几何未变化时零分配跳过。
    pub fn sync_all_window_geometries_to_runtimes_if_dirty(&mut self) -> bool {
        if !self.geometries_dirty {
            return false;
        }
        self.sync_all_window_geometries_to_runtimes();
        true
    }

    /// Broadcasts the current in-process multi-window geometry snapshot into every registered `AppRuntime`.
    pub fn sync_all_window_geometries_to_runtimes(&mut self) {
        let current = self.all_window_geometries();
        if !self.geometries_dirty
            && self
                .last_broadcast_geometries
                .as_deref()
                .is_some_and(|prev| prev == &current)
        {
            return;
        }
        let snapshot = Arc::new(current);
        let work_areas_snapshot = (!self.headless_work_areas.is_empty())
            .then(|| Arc::new(self.headless_work_areas.clone()));
        for slot in self.registry.iter_mut() {
            let bounds = self
                .floating_host
                .get(slot.id)
                .map(|s| s.outer_rect)
                .unwrap_or_else(|| slot.context.outer_bounds());
            slot.context.runtime.set_window_outer_bounds(bounds);
            slot.context
                .runtime
                .set_all_window_geometries(Arc::clone(&snapshot));
            if let Some(work_areas) = &work_areas_snapshot {
                slot.context
                    .runtime
                    .set_monitor_work_areas(Arc::clone(work_areas));
            }
        }
        self.last_broadcast_geometries = Some(snapshot);
        self.geometries_dirty = false;
        self.geometry_broadcast_count = self.geometry_broadcast_count.saturating_add(1);
    }

    /// 跨窗口单会话互斥：关闭除 `except` 以外所有窗口内的可轻关闭临时浮层（如上下文菜单）。
    pub fn dismiss_other_windows_transient_overlays(&mut self, except: Option<WindowId>) -> usize {
        let mut closed_count = 0usize;
        for slot in self.registry.iter_mut() {
            if Some(slot.id) == except {
                continue;
            }
            let closed = slot.context.runtime.dismiss_transient_overlays(false);
            closed_count += closed.len();
        }
        closed_count
    }

    /// 查询指定窗口当前是否可见。
    #[must_use]
    pub fn window_visible(&self, id: WindowId) -> Option<bool> {
        self.floating_host
            .get(id)
            .map(|s| s.visible)
            .or_else(|| self.registry.iter().find(|s| s.id == id).map(|s| s.visible))
    }

    /// 查询指定浮窗的实例代次（仅销毁重建时递增，热切换保持不变）。
    #[must_use]
    pub fn window_generation(&self, id: WindowId) -> Option<u64> {
        self.floating_host.get(id).map(|s| s.generation)
    }

    /// 查询指定浮窗最近一次边缘磁吸记录的相对显示器锚点。
    #[must_use]
    pub fn last_snap_anchor(&self, id: WindowId) -> Option<RelativeMonitorAnchor> {
        self.floating_host.get(id).and_then(|s| s.last_snap_anchor)
    }

    /// 查询当前拥有键盘焦点的窗口 ID。
    #[must_use]
    pub const fn focused_window_id(&self) -> Option<WindowId> {
        self.focused_window_id
    }

    /// 获取当前协调器持有的浮窗平台能力矩阵。
    #[must_use]
    pub const fn floating_capabilities(&self) -> FloatingWindowCapabilities {
        self.floating_host.capabilities()
    }

    /// 在无头模式下注入平台能力矩阵（用于测试 Win32 / X11 / Wayland 降级路径）。
    pub fn set_headless_capabilities(&mut self, caps: FloatingWindowCapabilities) {
        self.floating_host.set_capabilities(caps);
        let ids: Vec<WindowId> = self.registry.iter().map(|slot| slot.id).collect();
        for id in ids {
            if let Some(ctx) = self.registry.get_mut(id) {
                ctx.runtime
                    .sync_supports_global_window_positioning(caps.supports_global_positioning);
            }
        }
    }

    /// 在无头模式下注入多显示器工作区列表（用于测试负坐标辅屏、避让与边缘磁吸）。
    pub fn set_headless_work_areas(&mut self, areas: Vec<MonitorWorkArea>) {
        self.headless_work_areas = areas;
        let snapshot = Arc::new(self.headless_work_areas.clone());
        for slot in self.registry.iter_mut() {
            slot.context
                .runtime
                .set_monitor_work_areas(Arc::clone(&snapshot));
        }
    }

    /// 返回当前已注入的多显示器物理边界与 DPI 工作区列表。
    #[must_use]
    pub fn headless_work_areas(&self) -> &[MonitorWorkArea] {
        &self.headless_work_areas
    }

    /// 配置指定窗口的屏幕物理坐标原点（供无头多窗测试与原生窗口移动事件同步）。
    pub fn set_window_screen_origin(&mut self, id: WindowId, origin: (i32, i32)) -> bool {
        let Some(ctx) = self.registry.get_mut(id) else {
            return false;
        };
        ctx.set_screen_origin(origin);
        ctx.runtime.set_window_screen_origin(origin, id);
        self.geometries_dirty = true;
        self.sync_all_window_geometries_to_runtimes();
        true
    }

    /// 配置指定窗口的操作系统 DPI 缩放比例。
    pub fn set_window_os_scale(&mut self, id: WindowId, os_scale: f32) -> bool {
        let Some(ctx) = self.registry.get_mut(id) else {
            return false;
        };
        ctx.set_os_scale(os_scale);
        self.geometries_dirty = true;
        self.sync_all_window_geometries_to_runtimes();
        true
    }

    /// 查询指定窗口当前的操作系统 DPI 缩放比例。
    #[must_use]
    pub fn window_os_scale(&self, id: WindowId) -> Option<f32> {
        self.registry.get(id).map(|ctx| ctx.os_scale)
    }

    /// 将统一的 [`unbound_anim::MotionPolicy`] 透传至全部已注册窗口运行时。
    pub fn set_motion_policy_all(&mut self, policy: unbound_anim::MotionPolicy) {
        for slot in self.registry.iter_mut() {
            slot.context.runtime.set_motion_policy(policy);
        }
    }

    /// 结合系统减弱动画偏好解析 [`unbound_theme::MotionSettings`] 并同步至全部已注册窗口运行时。
    pub fn apply_motion_settings_all(&mut self, settings: &unbound_theme::MotionSettings) {
        let policy = settings.resolve_policy(unbound_platform::prefers_reduced_motion());
        self.set_motion_policy_all(policy);
    }

    /// 将统一的 [`unbound_theme::LoadingFeedbackPolicy`] 透传至全部已注册窗口运行时。
    pub fn set_loading_feedback_policy_all(
        &mut self,
        policy: unbound_theme::LoadingFeedbackPolicy,
    ) {
        let normalized = policy.normalized();
        for slot in self.registry.iter_mut() {
            slot.context.runtime.set_loading_feedback_policy(normalized);
        }
    }

    /// 解析 [`unbound_theme::LoadingFeedbackSettings`] 并同步至全部已注册窗口运行时。
    pub fn apply_loading_feedback_settings_all(
        &mut self,
        settings: &unbound_theme::LoadingFeedbackSettings,
    ) {
        self.set_loading_feedback_policy_all(settings.resolve_policy());
    }

    /// 将源窗口局部逻辑坐标映射为屏幕物理坐标。
    #[must_use]
    pub fn local_to_screen_physical(
        &self,
        source_id: WindowId,
        local_logical: Vec2,
    ) -> Option<Vec2> {
        self.registry
            .get(source_id)
            .map(|ctx| ctx.local_to_screen_physical(local_logical))
    }

    /// 将屏幕物理坐标映射为目标窗口局部逻辑坐标。
    #[must_use]
    pub fn screen_physical_to_window_local(
        &self,
        target_id: WindowId,
        screen_physical: Vec2,
    ) -> Option<Vec2> {
        self.registry
            .get(target_id)
            .map(|ctx| ctx.screen_physical_to_local(screen_physical))
    }

    /// 在全部已注册窗口中按屏幕物理坐标命中目标窗口，并返回 `(target_window, target_local_logical)`。
    #[must_use]
    pub fn hit_test_screen_window(&self, screen_physical: Vec2) -> Option<(WindowId, Vec2)> {
        self.hit_test_screen_window_excluding(screen_physical, None)
    }

    /// 注入自定义跨窗拖拽与 OS Z 序探测后端（测试可注入 `VirtualPlatformDnD`）。
    pub fn set_drag_probe(&mut self, probe: Arc<dyn PlatformDragProbe>) {
        self.drag_probe = probe;
    }

    /// 读取当前绑定的 OS Z 序与拖拽探测后端。
    #[must_use]
    pub fn drag_probe(&self) -> &Arc<dyn PlatformDragProbe> {
        &self.drag_probe
    }

    /// 查询指定窗口绑定的 OS 原生句柄（Windows `HWND` / X11 `Window`）。
    #[must_use]
    pub fn window_hwnd(&self, id: WindowId) -> Option<isize> {
        self.registry.hwnd(id)
    }

    /// 更新指定窗口绑定的 OS 原生句柄（无头测试或窗口句柄延迟绑定时使用）。
    pub fn set_window_hwnd(&mut self, id: WindowId, hwnd: Option<isize>) -> bool {
        self.registry.set_hwnd(id, hwnd)
    }

    /// 读取进程内窗口最近激活序（MRU，索引 0 为最近激活窗口）。
    #[must_use]
    pub fn mru_window_order(&self) -> &[WindowId] {
        &self.mru_window_order
    }

    /// 记录指定窗口获得焦点或被用户激活，将其提升至进程内 MRU 栈顶。
    pub fn record_window_activated(&mut self, id: WindowId) {
        self.mru_window_order.retain(|&wid| wid != id);
        self.mru_window_order.insert(0, id);
    }

    /// 将已销毁窗口从进程内 MRU 激活序中移除。
    fn remove_from_mru(&mut self, id: WindowId) {
        self.mru_window_order.retain(|&wid| wid != id);
    }

    /// 判断窗口槽位是否满足跨窗停靠命中条件（可见、非点击穿透、非幽灵窗、非原生弹窗）。
    fn is_window_dock_hittable(&self, slot: &WindowSlot<Box<WindowContext<A>>>) -> bool {
        if self.native_popup_owners.contains_key(&slot.id) {
            return false;
        }
        let floating = self.floating_host.get(slot.id);
        let visible = floating.map_or(slot.visible, |s| s.visible);
        let role = floating.map_or(slot.context.config.role, |s| s.role);
        let stealth = self
            .window_visual_stealth
            .get(&slot.id)
            .copied()
            .unwrap_or(false);
        let targeted_click_through = self
            .window_click_through
            .get(&slot.id)
            .copied()
            .unwrap_or(false);
        let click_through = stealth
            || targeted_click_through
            || floating.map_or(slot.context.config.floating_policy.click_through, |s| {
                s.effective_policy.click_through
            });
        visible && !click_through && role != WindowRole::Ghost
    }

    /// 单一有效停靠准入真源：综合基础可命中性、显式准入开关、不透明覆盖层遮挡与系统全屏状态。
    fn effective_accepts_dock_drop(&self, slot: &WindowSlot<Box<WindowContext<A>>>) -> bool {
        self.is_window_dock_hittable(slot) && slot.context.runtime.runtime_accepts_dock_drop()
    }

    /// 判断除 `excluded_windows` 外是否存在至少一个具备 OS 句柄的实体可命中窗（含实体拒收窗）。
    fn has_probeable_dock_hwnd(&self, excluded_windows: &[WindowId]) -> bool {
        self.registry.iter().any(|slot| {
            !excluded_windows.contains(&slot.id)
                && self.is_window_dock_hittable(slot)
                && slot.hwnd.is_some()
        })
    }

    /// 构造用于 OS 顶层窗口 Z 序探测的排除集与自有候选句柄过滤器。
    ///
    /// 自动排除 `excluded_windows`、所有幽灵窗、原生弹窗以及不可见/点击穿透窗口；
    /// 对于可见实体但不可停靠的窗口（实体拒收窗），既不加入 `excluded_hwnds` 也不加入
    /// `app_target_hwnds`，确保 OS Z 序探测将其视为不透明遮挡并短路返回，绝不穿透后方窗口。
    #[must_use]
    pub fn build_z_order_probe_filter(&self, excluded_windows: &[WindowId]) -> ZOrderProbeFilter {
        let mut filter = ZOrderProbeFilter::for_current_process();
        for slot in self.registry.iter() {
            let is_excluded =
                excluded_windows.contains(&slot.id) || !self.is_window_dock_hittable(slot);
            if is_excluded {
                if let Some(hwnd) = slot.hwnd {
                    filter.exclude_hwnd(hwnd);
                }
            } else if self.effective_accepts_dock_drop(slot) {
                if let Some(hwnd) = slot.hwnd {
                    filter.app_target_hwnds.push(hwnd);
                }
            }
        }
        filter
    }

    /// 基于 OS Z 序探测生成供 `unbound-workspace` 消费的顶层窗口约束提示。
    #[must_use]
    pub fn probe_os_topmost_window_hint(
        &self,
        screen_physical: Vec2,
        excluded_windows: &[WindowId],
    ) -> unbound_workspace::OsTopmostWindowHint {
        let filter = self.build_z_order_probe_filter(excluded_windows);
        if filter.app_target_hwnds.is_empty() && !self.has_probeable_dock_hwnd(excluded_windows) {
            return unbound_workspace::OsTopmostWindowHint::Unconstrained;
        }
        let screen_pt = (
            screen_physical.x.round() as i32,
            screen_physical.y.round() as i32,
        );
        match self
            .drag_probe
            .probe_topmost_window_at_point(screen_pt.0, screen_pt.1, &filter)
        {
            ZOrderHitTarget::AppWindow { hwnd, .. } => {
                if let Some(wid) = self.registry.window_id_by_hwnd(hwnd) {
                    if !excluded_windows.contains(&wid) && self.accepts_dock_drop(wid) {
                        unbound_workspace::OsTopmostWindowHint::AppWindow(
                            unbound_workspace::WindowId(wid.0),
                        )
                    } else {
                        unbound_workspace::OsTopmostWindowHint::OccludedOrExternal
                    }
                } else {
                    unbound_workspace::OsTopmostWindowHint::OccludedOrExternal
                }
            }
            ZOrderHitTarget::ExternalWindow { .. } | ZOrderHitTarget::DesktopBlank => {
                unbound_workspace::OsTopmostWindowHint::OccludedOrExternal
            }
            ZOrderHitTarget::Unsupported => unbound_workspace::OsTopmostWindowHint::Unconstrained,
        }
    }

    /// 在全部已注册窗口中按屏幕物理坐标命中目标窗口，并可选排除指定窗口（如整窗拖拽时的源窗口或当前拆出的活窗）。
    #[must_use]
    pub fn hit_test_screen_window_excluding(
        &self,
        screen_physical: Vec2,
        exclude_window: Option<WindowId>,
    ) -> Option<(WindowId, Vec2)> {
        if let Some(excluded) = exclude_window {
            self.hit_test_screen_window_excluding_many(screen_physical, &[excluded])
        } else {
            self.hit_test_screen_window_excluding_many(screen_physical, &[])
        }
    }

    /// 在全部已注册窗口中按屏幕物理坐标命中目标窗口，支持排除多个窗口并优先依据 OS Z 序短路遮挡/空白桌面。
    ///
    /// - 当存在绑定 OS 句柄的候选窗时，先调用 `drag_probe` 执行 OS 顶层 Z 序探测：
    ///   - `AppWindow`：严格锁定该单一顶层自有窗；
    ///   - `ExternalWindow` / `DesktopBlank`：直接短路返回 `None`（窗外自由空间），防止穿透第三方窗口；
    ///   - `Unsupported`（Wayland / 无头）：回退至进程内 **MRU 激活序**。
    #[must_use]
    pub fn hit_test_screen_window_excluding_many(
        &self,
        screen_physical: Vec2,
        excluded_windows: &[WindowId],
    ) -> Option<(WindowId, Vec2)> {
        let filter = self.build_z_order_probe_filter(excluded_windows);
        if !filter.app_target_hwnds.is_empty() || self.has_probeable_dock_hwnd(excluded_windows) {
            let screen_pt = (
                screen_physical.x.round() as i32,
                screen_physical.y.round() as i32,
            );
            match self
                .drag_probe
                .probe_topmost_window_at_point(screen_pt.0, screen_pt.1, &filter)
            {
                ZOrderHitTarget::AppWindow { hwnd, .. } => {
                    let target_id = self.registry.window_id_by_hwnd(hwnd)?;
                    if excluded_windows.contains(&target_id) {
                        return None;
                    }
                    let slot = self.registry.iter().find(|s| s.id == target_id)?;
                    if self.effective_accepts_dock_drop(slot)
                        && slot
                            .context
                            .screen_bounds_physical()
                            .contains_point(screen_physical)
                    {
                        return Some((
                            slot.id,
                            slot.context.screen_physical_to_local(screen_physical),
                        ));
                    }
                    return None;
                }
                ZOrderHitTarget::ExternalWindow { .. } | ZOrderHitTarget::DesktopBlank => {
                    return None;
                }
                ZOrderHitTarget::Unsupported => {
                    // Wayland 或无头环境下回退至进程内 MRU 激活序。
                }
            }
        }

        // 回退路径：按进程内 MRU（最近激活序）优先命中，替代旧注册序。
        for &mru_id in &self.mru_window_order {
            if excluded_windows.contains(&mru_id) {
                continue;
            }
            let Some(slot) = self.registry.iter().find(|s| s.id == mru_id) else {
                continue;
            };
            if !self.is_window_dock_hittable(slot) {
                continue;
            }
            if slot
                .context
                .screen_bounds_physical()
                .contains_point(screen_physical)
            {
                // 实体拒收窗立即阻断穿透，绝不继续向下命中被遮挡的底层窗口。
                if !self.effective_accepts_dock_drop(slot) {
                    return None;
                }
                return Some((
                    slot.id,
                    slot.context.screen_physical_to_local(screen_physical),
                ));
            }
        }

        // 安全兜底：扫描尚未进入 MRU 列表的可见窗口槽位。
        for slot in self.registry.iter() {
            if excluded_windows.contains(&slot.id) || self.mru_window_order.contains(&slot.id) {
                continue;
            }
            if !self.is_window_dock_hittable(slot) {
                continue;
            }
            if slot
                .context
                .screen_bounds_physical()
                .contains_point(screen_physical)
            {
                if !self.effective_accepts_dock_drop(slot) {
                    return None;
                }
                return Some((
                    slot.id,
                    slot.context.screen_physical_to_local(screen_physical),
                ));
            }
        }
        None
    }

    /// Hit-tests visible, non-click-through windows in unified virtual desktop physical pixel
    /// coordinates and converts the hit point into target client logical coordinates using each
    /// window's Per-Monitor DPI v2 scale factor.
    #[must_use]
    pub fn hit_test_window_physical(
        &self,
        screen_x: i32,
        screen_y: i32,
        exclude_window: Option<WindowId>,
    ) -> Option<(WindowId, Vec2)> {
        let mut candidates = Vec::new();
        for slot in self.registry.iter() {
            if exclude_window == Some(slot.id) {
                continue;
            }
            let floating = self.floating_host.get(slot.id);
            let visible = floating.map_or(slot.visible, |s| s.visible);
            let stealth = self
                .window_visual_stealth
                .get(&slot.id)
                .copied()
                .unwrap_or(false);
            let targeted_click_through = self
                .window_click_through
                .get(&slot.id)
                .copied()
                .unwrap_or(false);
            let click_through = stealth
                || targeted_click_through
                || floating.map_or(slot.context.config.floating_policy.click_through, |s| {
                    s.effective_policy.click_through
                });
            if !visible || click_through {
                continue;
            }
            let bounds = slot.context.screen_bounds_physical();
            let rect = ScreenRect::new(
                bounds.origin.x.round() as i32,
                bounds.origin.y.round() as i32,
                bounds.size.x.round().max(1.0) as u32,
                bounds.size.y.round().max(1.0) as u32,
            );
            let scale = f64::from(slot.context.runtime.context().effective_scale().max(0.01));
            candidates.push((slot.id.0, rect, scale));
        }
        virtual_desktop_hit_to_client_logical(&candidates, screen_x, screen_y)
            .map(|(id, (lx, ly))| (WindowId(id), Vec2::new(lx, ly)))
    }

    /// Wakes an in-process target window during cross-window drag hover so idle/throttled
    /// windows immediately redraw their drop target highlight.
    pub fn wake_window_for_cross_drag(&mut self, target_id: WindowId, now: Instant) -> bool {
        let Some(target_ctx) = self.registry.get_mut(target_id) else {
            return false;
        };
        let _ = now;
        target_ctx.note_pending_pacer_immediate();
        target_ctx.note_pending_pacer_activity();
        target_ctx.runtime.mark(crate::DirtyFlags::PAINT);
        self.cross_drag_wake_count = self.cross_drag_wake_count.saturating_add(1);
        if let Some(waker) = &self.waker {
            waker();
        }
        true
    }

    /// Returns the total number of cross-window hover wakes issued.
    #[must_use]
    pub const fn cross_drag_wake_count(&self) -> u64 {
        self.cross_drag_wake_count
    }

    /// Returns the active cross-screen drag proxy ghost window state, if any.
    #[must_use]
    pub fn drag_proxy_ghost(&self) -> Option<&crate::DragProxyGhostState> {
        self.floating_host.drag_proxy()
    }

    /// Returns the persistent pooled `GhostPurpose::DragProxy` window id, if bound.
    #[must_use]
    pub const fn pooled_drag_proxy_window_id(&self) -> Option<WindowId> {
        self.floating_host.pooled_drag_proxy_window_id()
    }

    /// 返回当前进程级唯一激活的拖拽会话类别。
    #[must_use]
    pub const fn active_drag_kind(&self) -> unbound_workspace::ActiveDragKind {
        self.drag_arbitrator.active()
    }

    /// 只读访问进程级拖拽互斥仲裁器。
    #[must_use]
    pub const fn drag_arbitrator(&self) -> &unbound_workspace::DragSessionArbitrator {
        &self.drag_arbitrator
    }

    /// 尝试开启进程级拖拽会话；若已有其他会话占坑则返回冲突错误。
    pub fn try_begin_drag_session(
        &mut self,
        kind: unbound_workspace::ActiveDragKind,
    ) -> Result<(), unbound_workspace::DragConflict> {
        self.drag_arbitrator.try_begin(kind)
    }

    /// 结束与 `expected` 匹配的进程级拖拽会话，并同步清理悬停计时器与反馈胶囊幽灵窗。
    pub fn end_drag_session(&mut self, expected: unbound_workspace::ActiveDragKind) -> bool {
        let ended = self.drag_arbitrator.end(expected);
        if ended {
            self.tab_hover_timer.reset();
            if self.active_drag_hud.take().is_some() || self.active_drag_composite.take().is_some()
            {
                self.close_drag_proxy_ghost_window();
            }
        }
        ended
    }

    /// 强制取消当前全部活跃拖拽会话（含跨窗停靠路由、悬停切页计时器与反馈胶囊）。
    pub fn force_cancel_drag_session(&mut self) -> unbound_workspace::ActiveDragKind {
        let prev = self.drag_arbitrator.force_cancel();
        self.tab_hover_timer.reset();
        self.active_drag_hud = None;
        self.active_drag_composite = None;
        self.close_drag_proxy_ghost_window();
        prev
    }

    /// 当前是否允许文件/数据投放区响应（工作区拖拽期间强制静默）。
    #[must_use]
    pub const fn allows_file_drop_zone(&self) -> bool {
        self.drag_arbitrator.allows_file_drop_zone()
    }

    /// Returns whether the process-wide drag arbitrator holds an internal drag session.
    ///
    /// External data drags (`ActiveDragKind::DataDrag { is_external: true, .. }`) are excluded
    /// so elevated external hover polling does not self-interrupt.
    #[must_use]
    pub const fn is_internal_drag_active(&self) -> bool {
        !matches!(
            self.drag_arbitrator.active(),
            unbound_workspace::ActiveDragKind::None
                | unbound_workspace::ActiveDragKind::DataDrag {
                    is_external: true,
                    ..
                }
        )
    }

    /// 原子派发平台入站文件悬停事件至目标窗口，并同步进程级拖拽仲裁器。
    pub fn dispatch_platform_file_hover(&mut self, id: WindowId, ev: PlatformFileDropEvent) {
        if !self.drag_arbitrator.allows_file_drop_zone() {
            return;
        }
        let Some(ctx) = self.registry.get_mut(id) else {
            return;
        };
        let external = unbound_workspace::ActiveDragKind::DataDrag {
            source_window: None,
            is_external: true,
        };
        let _ = self.drag_arbitrator.try_begin(external);
        let pos = ev.pos.map(|(x, y)| Vec2::new(x, y));
        let mods = translate_modifiers(ev.modifiers);
        ctx.runtime.file_hover_with(ev.paths, pos, mods);
    }

    /// 原子批量派发平台入站文件拖放事件至目标窗口，并在整批投递完成后再结束外部拖拽仲裁。
    pub fn dispatch_platform_file_drop(&mut self, id: WindowId, ev: PlatformFileDropEvent) {
        if !self.drag_arbitrator.allows_file_drop_zone() {
            return;
        }
        let Some(ctx) = self.registry.get_mut(id) else {
            return;
        };
        let pos = ev.pos.map(|(x, y)| Vec2::new(x, y));
        let mods = translate_modifiers(ev.modifiers);
        ctx.runtime.file_drop_with(ev.paths, pos, mods);
        let external = unbound_workspace::ActiveDragKind::DataDrag {
            source_window: None,
            is_external: true,
        };
        let _ = self.drag_arbitrator.end(external);
        self.tab_hover_timer.reset();
        self.active_drag_hud = None;
    }

    /// 当前是否允许工作区停靠与分屏预览（数据拖拽期间强制屏蔽）。
    #[must_use]
    pub fn allows_workspace_docking(&self) -> bool {
        self.has_any_cross_window_docking_window()
            && self.drag_arbitrator.allows_workspace_docking()
    }

    /// 返回当前同步中的统一拖拽反馈胶囊规格（若有）。
    #[must_use]
    pub fn active_drag_hud(&self) -> Option<&unbound_widgets::DragFeedbackHudSpec> {
        self.active_drag_hud.as_ref()
    }

    /// 更新当前同步中的统一拖拽反馈胶囊规格（不单独重建幽灵窗）。
    pub fn set_active_drag_hud(&mut self, spec: Option<unbound_widgets::DragFeedbackHudSpec>) {
        self.active_drag_hud = spec;
    }

    /// Sets or clears the composite visual payload for `GhostPurpose::DragProxy`.
    pub fn set_active_drag_composite(&mut self, payload: Option<DragProxyCompositePayload>) {
        self.active_drag_composite = payload;
    }

    /// Returns the active composite visual payload for `GhostPurpose::DragProxy`, if any.
    #[must_use]
    pub fn active_drag_composite(&self) -> Option<&DragProxyCompositePayload> {
        self.active_drag_composite.as_ref()
    }

    /// Returns `true` when the persistent `GhostPurpose::DragProxy` window is actively visible.
    #[must_use]
    pub fn is_drag_proxy_active(&self) -> bool {
        self.floating_host
            .drag_proxy()
            .is_some_and(|p| p.purpose == GhostPurpose::DragProxy && p.visible)
    }

    /// Returns `false` when the persistent `DragProxy` ghost window is visible so the source
    /// window suppresses its local drag overlay and prevents double-shadow artifacts.
    #[must_use]
    pub fn should_draw_local_drag_overlay(&self) -> bool {
        !self.is_drag_proxy_active()
    }

    /// Emits GPU primitives for the active `DragProxyCompositePayload` using `SharedSnapshotTexture`
    /// and [`unbound_widgets::emit_drag_composite`].
    pub fn emit_drag_proxy_composite(
        &self,
        renderer: &mut Renderer,
        cursor_local: Vec2,
        work_area: unbound_math::Rect,
        text_ctx: Option<&mut unbound_widgets::TextCtx<'_>>,
        z_base: u16,
    ) -> Option<(
        unbound_widgets::WidgetOutput,
        unbound_widgets::DragCompositeLayout,
        Option<u32>,
    )> {
        let payload = self.active_drag_composite.as_ref()?;
        let layout = unbound_widgets::DragCompositeLayout::solve(
            cursor_local,
            work_area,
            payload.preview_size,
            payload.total_count,
            &payload.hud_spec,
            &unbound_widgets::DragCompositeLayoutConfig::default(),
            z_base,
        );
        let tokens = unbound_widgets::DragHudTokens::standard();
        if let Some(snapshot) = payload.snapshot.as_ref() {
            if let Ok(tex_slot) =
                renderer.register_external_texture(snapshot.view(), snapshot.sampler())
            {
                let out = unbound_widgets::emit_drag_composite(
                    unbound_widgets::DragPreviewSource::Texture {
                        tex_slot,
                        uv_rect: [0.0, 0.0, 1.0, 1.0],
                        corner_radius: payload.corner_radius,
                        opacity: payload.opacity,
                    },
                    &payload.hud_spec,
                    &layout,
                    tokens,
                    text_ctx,
                );
                return Some((out, layout, Some(tex_slot)));
            }
        }
        let out = unbound_widgets::emit_drag_feedback_hud_with_text(
            &payload.hud_spec,
            layout.hud_rect,
            tokens,
            &[],
            &[],
            text_ctx,
            layout.hud_z,
        );
        Some((out, layout, None))
    }

    /// 使用当前缓存的 `active_drag_hud` 规格统一发射 `DragFeedbackHud` 渲染图元。
    #[must_use]
    pub fn emit_active_drag_feedback_hud(
        &self,
        rect: unbound_math::Rect,
        text_ctx: Option<&mut unbound_widgets::TextCtx<'_>>,
        z: u16,
    ) -> Option<unbound_widgets::WidgetOutput> {
        let spec = self.active_drag_hud.as_ref()?;
        Some(unbound_widgets::emit_drag_feedback_hud_with_text(
            spec,
            rect,
            unbound_widgets::DragHudTokens::standard(),
            &[],
            &[],
            text_ctx,
            z,
        ))
    }

    /// 同步窗口 `WindowDrag` 期间的可选不透明度（默认保持 `1.0` 不透明）。
    pub fn sync_window_drag_opacity(&mut self, window_id: WindowId, opacity: f32) -> bool {
        let clamped = if opacity.is_finite() {
            opacity.clamp(0.05, 1.0)
        } else {
            1.0
        };
        if (clamped - 1.0).abs() < 1e-4 {
            self.window_opacities.remove(&window_id);
        } else {
            self.window_opacities.insert(window_id, clamped);
        }
        self.registry.get(window_id).is_some()
    }

    /// 查询指定窗口当前的拖拽不透明度（未设置时返回 `1.0`）。
    #[must_use]
    pub fn window_drag_opacity(&self, window_id: WindowId) -> f32 {
        self.window_opacities
            .get(&window_id)
            .copied()
            .unwrap_or(1.0)
    }

    /// 复位指定窗口的不透明度为 `1.0`。
    pub fn reset_window_drag_opacity(&mut self, window_id: WindowId) {
        let _ = self.sync_window_drag_opacity(window_id, 1.0);
    }

    /// 供主事件循环定期调用的 `16ms` 拖拽异常中断看门狗巡检接口；
    /// 一旦裁决取消并回滚，立即清理幽灵窗、HUD、帧快照与副窗半透明状态。
    pub fn tick_drag_watchdog(
        &mut self,
        drag_coordinator: &mut crate::workspace_drag::WorkspaceDragCoordinator,
        input: crate::workspace_drag::WatchdogTickInput,
    ) -> crate::workspace_drag::WatchdogVerdict {
        let verdict = drag_coordinator.tick_watchdog(input);
        if matches!(
            verdict,
            crate::workspace_drag::WatchdogVerdict::CancelAndRollback(_)
        ) {
            self.clear_drag_feedback_hud();
            let dimmed_ids: Vec<WindowId> = self.window_opacities.keys().copied().collect();
            for wid in dimmed_ids {
                let _ = self.set_target_window_visual_opacity(wid, 1.0);
            }
            self.window_opacities.clear();
            let _ = self.drag_arbitrator.force_cancel();
        }
        verdict
    }

    /// 构建并同步统一无焦点拖拽反馈胶囊至 `GhostPurpose::DragProxy` 幽灵窗。
    ///
    /// 自动结合多屏工作区边界与光标避让偏移计算安全屏幕矩形，避免遮挡光标或跨屏裁切。
    pub fn sync_drag_feedback_hud(
        &mut self,
        source_window: WindowId,
        cursor_screen_physical: Vec2,
        spec: unbound_widgets::DragFeedbackHudSpec,
    ) -> unbound_widgets::DragFeedbackHudLayout {
        let layout = unbound_widgets::build_drag_hud_layout(&spec);
        let monitor_rects: Vec<unbound_math::Rect> = self
            .headless_work_areas
            .iter()
            .map(|area| {
                unbound_math::Rect::new(
                    area.work_area.x as f32,
                    area.work_area.y as f32,
                    area.work_area.width as f32,
                    area.work_area.height as f32,
                )
            })
            .collect();
        let cursor_probe = ScreenRect::new(
            cursor_screen_physical.x.round() as i32,
            cursor_screen_physical.y.round() as i32,
            1,
            1,
        );
        let monitor_scale = if !self.headless_work_areas.is_empty() {
            let area = self.select_work_area_for_rect(cursor_probe);
            if area.scale_factor.is_finite() && area.scale_factor > 0.0 {
                area.scale_factor as f32
            } else {
                1.0
            }
        } else {
            self.window_os_scale(source_window).unwrap_or(1.0)
        };
        let physical_preferred_size = Vec2::new(
            layout.preferred_size.x * monitor_scale,
            layout.preferred_size.y * monitor_scale,
        );
        let physical_cursor_offset = Vec2::new(
            unbound_widgets::DRAG_HUD_CURSOR_OFFSET.x * monitor_scale,
            unbound_widgets::DRAG_HUD_CURSOR_OFFSET.y * monitor_scale,
        );
        let placed = unbound_widgets::position_drag_hud_rect(
            cursor_screen_physical,
            physical_preferred_size,
            &monitor_rects,
            physical_cursor_offset,
        );
        let screen_rect = ScreenRect::new(
            placed.origin.x.round() as i32,
            placed.origin.y.round() as i32,
            placed.size.x.round().max(1.0) as u32,
            placed.size.y.round().max(1.0) as u32,
        );
        let content = crate::DragProxyContent::hud_only(spec.clone());
        self.active_drag_hud = Some(spec);
        self.active_drag_proxy_content = Some(content);
        self.active_drag_proxy_shared_snapshot = None;
        self.active_drag_proxy_source_snapshot = None;
        self.sync_drag_proxy_ghost_state_with_purpose(
            source_window,
            &layout.primary_label,
            screen_rect,
            true,
            GhostPurpose::DragProxy,
        );
        if let Some(proxy_id) = self.floating_host.drag_proxy().and_then(|p| p.window_id) {
            self.push_drag_proxy_content_to_window(proxy_id);
        }
        layout
    }

    /// 同步透明拖拽代理窗（`GhostPurpose::DragProxy`）的位置、可见性与复合渲染内容：
    /// 若载荷携带源窗原始图元快照（`preview_snapshot`），则在源窗独立 `Renderer` 上一次性离屏光栅化为
    /// [`unbound_gpu::SharedSnapshotTexture`]，再由 `DragProxy` 窗口独立 `Renderer` 注册本地槽位绘制，
    /// 严守 Per-Window `AtlasSet` 与外部纹理槽位隔离红线。
    pub fn sync_drag_proxy_composite_state(
        &mut self,
        source_window: WindowId,
        title: &str,
        desired_rect: ScreenRect,
        visible: bool,
        content: crate::DragProxyContent,
    ) {
        self.prepare_drag_proxy_shared_snapshot(source_window, &content);
        self.active_drag_hud = Some(content.hud_spec.clone());
        self.active_drag_proxy_content = Some(content);
        self.sync_drag_proxy_ghost_state_with_purpose(
            source_window,
            title,
            desired_rect,
            visible,
            GhostPurpose::DragProxy,
        );
        if let Some(proxy_id) = self.floating_host.drag_proxy().and_then(|p| p.window_id) {
            self.push_drag_proxy_content_to_window(proxy_id);
        }
    }

    /// 在源窗 `Renderer` 上准备或复用 `DragProxy` 的离屏 [`unbound_gpu::SharedSnapshotTexture`]。
    fn prepare_drag_proxy_shared_snapshot(
        &mut self,
        source_window: WindowId,
        content: &crate::DragProxyContent,
    ) {
        if let Some(shared) = content.preview_shared_snapshot.clone() {
            self.active_drag_proxy_shared_snapshot = Some(shared);
            self.active_drag_proxy_source_snapshot = None;
            return;
        }
        let Some(src_snapshot) = content.preview_snapshot.clone() else {
            self.active_drag_proxy_shared_snapshot = None;
            self.active_drag_proxy_source_snapshot = None;
            return;
        };
        let source_dpi = self
            .registry
            .get(source_window)
            .map_or(1.0, |ctx| ctx.runtime.context().effective_scale())
            .clamp(0.5, 4.0);
        let cache_hit =
            self.active_drag_proxy_source_snapshot
                .as_ref()
                .is_some_and(|(cached, cached_dpi)| {
                    Arc::ptr_eq(cached, &src_snapshot) && (cached_dpi - source_dpi).abs() < 0.001
                })
                && self.active_drag_proxy_shared_snapshot.is_some();
        if cache_hit {
            return;
        }
        if let Some(source_ctx) = self.registry.get_mut(source_window) {
            if let Some(source_renderer) = source_ctx.renderer.as_mut() {
                match crate::rasterize_drag_snapshot_composite(
                    source_renderer,
                    &src_snapshot,
                    source_dpi,
                ) {
                    Ok(shared_tex) => {
                        self.active_drag_proxy_shared_snapshot = Some(Arc::new(shared_tex));
                        self.active_drag_proxy_source_snapshot = Some((src_snapshot, source_dpi));
                        return;
                    }
                    Err(err) => {
                        eprintln!(
                            "[unbound-app] Failed to rasterize DragProxy offscreen snapshot: {err:?}"
                        );
                    }
                }
            }
        }
        self.active_drag_proxy_shared_snapshot = None;
        self.active_drag_proxy_source_snapshot = None;
    }

    /// 将当前活跃的 `active_drag_proxy_content` 推送至指定 `DragProxy` 窗口运行时并请求重绘；
    /// 若存在源窗离屏光栅化的 [`unbound_gpu::SharedSnapshotTexture`]，则在代理窗自身 `Renderer` 上绑定本地槽位。
    fn push_drag_proxy_content_to_window(&mut self, proxy_id: WindowId) {
        let mut content = self.active_drag_proxy_content.clone().or_else(|| {
            self.active_drag_hud
                .clone()
                .map(crate::DragProxyContent::hud_only)
        });
        let shared_snapshot = content
            .as_ref()
            .and_then(|c| c.preview_shared_snapshot.clone())
            .or_else(|| self.active_drag_proxy_shared_snapshot.clone());
        if let Some(ctx) = self.registry.get_mut(proxy_id) {
            if let Some(resolved) = content.as_mut() {
                let bound_slot = ctx.bind_drag_proxy_shared_snapshot(shared_snapshot.clone());
                if let Some(slot) = bound_slot {
                    resolved.preview_texture_slot = Some(slot);
                    // 已绑定代理窗本地离屏快照纹理槽位，剥离源窗原始图元，杜绝跨窗图集/槽位误采样。
                    resolved.preview_snapshot = None;
                    if let Some(snap) = shared_snapshot.as_ref() {
                        let logical = snap.logical_size();
                        if logical[0] > 0.5 && logical[1] > 0.5 {
                            resolved.preview_size = Vec2::new(logical[0], logical[1]);
                        }
                    }
                }
            } else {
                ctx.release_drag_proxy_snapshot_slot();
            }
            ctx.runtime.set_drag_proxy_content(content);
            ctx.note_pending_pacer_immediate();
            // DragProxy 为 no_activate + click_through 窗口，内容变更后需通过原生同步队列主动触发重绘。
            self.pending_floating_live_syncs
                .entry(proxy_id)
                .or_default()
                .request_redraw = true;
        }
    }

    /// 清除当前拖拽反馈胶囊、真实帧快照并关闭关联的拖拽幽灵窗。
    pub fn clear_drag_feedback_hud(&mut self) {
        self.active_drag_hud = None;
        self.close_drag_proxy_ghost_window();
    }

    /// 配置数据拖拽悬停未激活 Tab 的自动切页延迟（默认 `500ms`）。
    pub fn set_tab_hover_activate_delay_ms(&mut self, delay_ms: u64) {
        self.tab_hover_timer.set_delay_ms(delay_ms);
    }

    /// 返回当前数据拖拽悬停未激活 Tab 的自动切页延迟（毫秒）。
    #[must_use]
    pub const fn tab_hover_activate_delay_ms(&self) -> u64 {
        self.tab_hover_timer.delay_ms()
    }

    /// 推进数据拖拽悬停未激活 Tab 的切页计时器；非 `ActiveDragKind::DataDrag` 时强制静音。
    pub fn update_drag_tab_hover(
        &mut self,
        target: Option<unbound_workspace::TabHoverTarget>,
        is_target_already_active: bool,
        now_ms: u64,
    ) -> Option<unbound_workspace::TabHoverActivated> {
        self.tab_hover_timer.update(
            self.drag_arbitrator.active(),
            target,
            is_target_already_active,
            now_ms,
        )
    }

    /// 复位数据拖拽悬停切页计时器。
    pub fn reset_drag_tab_hover(&mut self) {
        self.tab_hover_timer.reset();
    }

    fn clamp_drag_proxy_rect(&self, desired: ScreenRect) -> ScreenRect {
        if self
            .floating_host
            .capabilities()
            .supports_global_positioning
            && !self.headless_work_areas.is_empty()
        {
            let area = self.select_work_area_for_rect(desired);
            clamp_rect_to_work_area(desired, area.work_area)
        } else {
            desired
        }
    }

    /// 同步跨屏拖拽代理幽灵窗的位置、可见性与元数据（默认用途为 [`GhostPurpose::DragProxy`]）。
    pub fn sync_drag_proxy_ghost_state(
        &mut self,
        source_window: WindowId,
        title: &str,
        desired_rect: ScreenRect,
        visible: bool,
    ) {
        self.sync_drag_proxy_ghost_state_with_purpose(
            source_window,
            title,
            desired_rect,
            visible,
            GhostPurpose::DragProxy,
        );
    }

    /// 同步指定结构化用途的跨屏拖拽代理幽灵窗状态（覆盖首次入队、待建队列复用与已建窗口复用）。
    pub fn sync_drag_proxy_ghost_state_with_purpose(
        &mut self,
        source_window: WindowId,
        title: &str,
        desired_rect: ScreenRect,
        visible: bool,
        purpose: GhostPurpose,
    ) {
        let clamped_rect = self.clamp_drag_proxy_rect(desired_rect);
        if self.floating_host.drag_proxy().is_none() {
            if !visible {
                return;
            }
            let token = self.allocate_launch_token();
            let reused_id = self
                .floating_host
                .begin_drag_proxy_with_purpose(
                    source_window,
                    title,
                    clamped_rect,
                    true,
                    purpose,
                    Some(token),
                )
                .window_id;
            if let Some(id) = reused_id {
                self.registry.set_visible(id, true);
                if let Some(ctx) = self.registry.get_mut(id) {
                    ctx.config.visible = true;
                    ctx.config.title = title.to_owned();
                    ctx.config.ghost_purpose = Some(purpose);
                    ctx.config.floating_policy.ghost_purpose = Some(purpose);
                    ctx.set_screen_origin((clamped_rect.x, clamped_rect.y));
                    ctx.set_outer_bounds(clamped_rect);
                    ctx.set_pacer_visible(true);
                }
                self.geometries_dirty = true;
                let sync = self.pending_floating_live_syncs.entry(id).or_default();
                sync.visible = Some(true);
                if self
                    .floating_host
                    .capabilities()
                    .supports_global_positioning
                {
                    sync.outer_rect = Some(clamped_rect);
                }
                return;
            }
            let (ghost_cfg, _) = crate::FloatingWindowSpec::drag_proxy_ghost(
                title,
                clamped_rect.width,
                clamped_rect.height,
                (clamped_rect.x, clamped_rect.y),
            )
            .with_ghost_purpose(purpose)
            .with_launch_token(token)
            .build();
            self.pending_windows
                .push_back(PendingWindowRequest::plain(ghost_cfg));
            return;
        }

        let Some((applied_rect, applied_visible, bound_id)) = self
            .floating_host
            .update_drag_proxy_with_metadata(title, clamped_rect, visible, purpose)
        else {
            return;
        };

        if let Some(id) = bound_id {
            self.registry.set_visible(id, applied_visible);
            if let Some(ctx) = self.registry.get_mut(id) {
                ctx.config.visible = applied_visible;
                ctx.config.title = title.to_owned();
                ctx.config.ghost_purpose = Some(purpose);
                ctx.config.floating_policy.ghost_purpose = Some(purpose);
                ctx.set_screen_origin((applied_rect.x, applied_rect.y));
                ctx.set_outer_bounds(applied_rect);
            }
            self.geometries_dirty = true;
            let sync = self.pending_floating_live_syncs.entry(id).or_default();
            sync.visible = Some(applied_visible);
            if self
                .floating_host
                .capabilities()
                .supports_global_positioning
            {
                sync.outer_rect = Some(applied_rect);
            }
        } else {
            // 代理窗尚未完成原生创建时，同步刷新待建队列中对应载荷的标题、用途、几何与可见性。
            let proxy_token = self
                .floating_host
                .drag_proxy()
                .and_then(|proxy| proxy.launch_token);
            let update_req = |req: &mut PendingWindowRequest| {
                let matched = match proxy_token {
                    Some(tok) => req.config.launch_token == Some(tok),
                    None => {
                        req.config.role == WindowRole::Ghost
                            && is_drag_proxy_purpose(req.config.ghost_purpose)
                    }
                };
                if matched {
                    req.config.title = title.to_owned();
                    req.config.ghost_purpose = Some(purpose);
                    req.config.floating_policy.ghost_purpose = Some(purpose);
                    req.config.visible = applied_visible;
                    req.config.width = applied_rect.width.max(1);
                    req.config.height = applied_rect.height.max(1);
                    req.config.position = WindowPosition::Physical {
                        x: applied_rect.x,
                        y: applied_rect.y,
                    };
                }
            };
            for req in &mut self.pending_windows {
                update_req(req);
            }
            for req in &mut self.pending_created_configs {
                update_req(req);
            }
        }
    }

    /// 关闭当前活跃的跨屏拖拽代理幽灵窗，并按令牌精确清理尚未创建的代理请求（绝不误删自定义幽灵窗）。
    pub fn close_drag_proxy_ghost_window(&mut self) {
        if let Some(proxy) = self.floating_host.drag_proxy() {
            if proxy.spawn_pending {
                let proxy_token = proxy.launch_token;
                let proxy_title = proxy.title.clone();
                let should_drop = |req: &PendingWindowRequest| match proxy_token {
                    Some(tok) => req.config.launch_token == Some(tok),
                    None => {
                        req.config.role == WindowRole::Ghost
                            && is_drag_proxy_purpose(
                                req.config
                                    .ghost_purpose
                                    .or(req.config.floating_policy.ghost_purpose),
                            )
                            && req.config.title == proxy_title
                    }
                };
                self.pending_windows.retain(|req| !should_drop(req));
                self.pending_created_configs.retain(|req| !should_drop(req));
            }
        }
        self.active_drag_hud = None;
        self.active_drag_composite = None;
        self.active_drag_proxy_content = None;
        self.active_drag_proxy_shared_snapshot = None;
        self.active_drag_proxy_source_snapshot = None;
        if let Some(pooled_id) = self.floating_host.hide_pooled_drag_proxy() {
            self.registry.set_visible(pooled_id, false);
            if let Some(ctx) = self.registry.get_mut(pooled_id) {
                ctx.config.visible = false;
                ctx.release_drag_proxy_snapshot_slot();
                ctx.runtime.set_drag_proxy_content(None);
                ctx.set_pacer_visible(false);
            }
            let sync = self
                .pending_floating_live_syncs
                .entry(pooled_id)
                .or_default();
            sync.visible = Some(false);
            self.geometries_dirty = true;
            return;
        }
        if let Some(ghost_id) = self.floating_host.end_drag_proxy() {
            if self.close_window(ghost_id) {
                self.pending_window_close_requests.push(ghost_id);
            }
        }
    }

    /// 统计当前注册表中处于可见状态的 `Standard` 主窗口数量。
    #[must_use]
    pub fn visible_window_count(&self) -> usize {
        self.registry
            .iter()
            .filter(|slot| slot.visible && slot.context.config.role == WindowRole::Standard)
            .count()
    }

    /// 判断是否存在尚未完成首帧提交或正等待隐藏态复显提交的窗口。
    #[must_use]
    pub(crate) fn has_pending_deferred_show(&self) -> bool {
        self.registry.iter().any(|slot| {
            (slot.context.deferred_show_on_first_frame && !slot.context.first_frame_presented)
                || slot.context.deferred_reveal.is_pending()
                || slot.context.content_shield.requires_high_priority_redraw()
        })
    }

    /// 判断是否存在正等待净帧隐藏提交完成的窗口。
    #[must_use]
    pub(crate) fn has_pending_deferred_hide(&self) -> bool {
        self.registry
            .iter()
            .any(|slot| slot.context.deferred_hide.is_pending())
    }

    /// 结合待延迟显隐状态判断是否应因无可见窗口且无存活托盘而退出事件循环。
    #[must_use]
    pub(crate) fn should_exit_windowless_now(&self) -> bool {
        !self.has_pending_deferred_show()
            && !self.has_pending_deferred_hide()
            && crate::should_exit_windowless(self.visible_window_count(), self.has_live_tray())
    }

    /// 判断当前待注册窗口是否应挂载主窗口启动画面与首帧延迟显窗（不得依赖硬编码 `WindowId(1)`）。
    #[must_use]
    pub(crate) fn should_attach_primary_splash(&self, role: WindowRole) -> bool {
        self.registry.primary().is_none() && role == WindowRole::Standard
    }

    /// 按主窗口判定结果将启动画面与延迟显窗配置应用到目标窗口上下文。
    pub(crate) fn configure_primary_splash_for_ctx(
        &self,
        ctx: &mut WindowContext<A>,
        role: WindowRole,
    ) -> bool {
        if !self.should_attach_primary_splash(role) {
            return false;
        }
        if self.primary_splash.enabled {
            ctx.splash = Some(crate::splash::SplashController::with_system_motion(
                self.primary_splash.clone(),
                Instant::now(),
            ));
            if let Some(handle) = self.primary_startup_handle.clone() {
                if let Some(waker) = &self.waker {
                    handle.bind_waker(Arc::clone(waker));
                }
                ctx.startup_handle = Some(handle);
            }
        }
        ctx.deferred_show_on_first_frame = self.primary_deferred_show;
        true
    }

    /// 返回多窗口协调器中是否存在任意窗口持有存活的托管系统托盘实例。
    #[must_use]
    pub fn has_live_tray(&self) -> bool {
        self.registry
            .iter()
            .any(|slot| slot.context.runtime.has_live_tray())
    }

    /// 无头派发原生关窗请求至指定窗口，并按 [`crate::WindowClosePolicy`] 执行保活/隐藏或路由命令；
    /// 返回该窗口是否已被实际关闭。
    pub fn dispatch_close_requested(&mut self, id: WindowId) -> bool {
        let visible_count = self.visible_window_count();
        let has_live_tray = self.has_live_tray();
        let (policy, action) = {
            let Some(ctx) = self.registry.get_mut(id) else {
                return false;
            };
            let policy = ctx.runtime.window_close_policy();
            let action = ctx
                .residency
                .handle_close_request(policy, visible_count, has_live_tray);
            if action == crate::CloseAction::HideToTray {
                let _ = ctx.deferred_reveal.cancel();
                let _ = ctx.deferred_hide.cancel();
                ctx.set_pacer_visible(false);
                ctx.was_suspended = true;
            }
            (policy, action)
        };
        match action {
            crate::CloseAction::HideToTray => {
                self.registry.set_visible(id, false);
                false
            }
            crate::CloseAction::Exit => {
                if self.close_window(id) {
                    self.pending_window_close_requests.push(id);
                }
                true
            }
            crate::CloseAction::DispatchToApp => {
                let stopped = self.registry.get_mut(id).is_some_and(|ctx| {
                    ctx.runtime.request_close_outcome().propagation == crate::Propagation::Stop
                });
                let (_, handled_close_or_hide) = self.route_window_commands_inner(id, false);
                if policy != crate::WindowClosePolicy::Custom
                    && !stopped
                    && !handled_close_or_hide
                    && self.registry.get(id).is_some()
                    && self.close_window(id)
                {
                    self.pending_window_close_requests.push(id);
                }
                self.registry.get(id).is_none()
            }
        }
    }

    /// 无头推进指定窗口的托盘事件排空、隐藏恢复与无托盘防僵尸退出判定。
    ///
    /// 返回 `true` 表示协调器已无可见主窗口且无存活托盘（或目标窗口已退出且注册表为空），应退出进程。
    pub fn step_tray_residency_headless(&mut self, id: WindowId) -> bool {
        let tray_events = {
            let Some(ctx) = self.registry.get_mut(id) else {
                if self.pending_app_exit
                    || self.registry.is_empty()
                    || self.should_exit_windowless_now()
                {
                    self.invoke_all_on_app_exit();
                    return true;
                }
                return false;
            };
            let (_, events) = ctx.runtime.drain_tray_events_with_list();
            ctx.runtime.report_tray_heartbeats();
            events
        };
        let saw_activated = tray_events
            .iter()
            .any(|ev| matches!(ev, unbound_platform::TrayEvent::Activated { .. }));
        let _ = self.route_window_commands(id);
        if self.registry.is_empty() {
            return true;
        }
        if saw_activated {
            let restored = self.registry.get_mut(id).is_some_and(|ctx| {
                let policy = ctx.runtime.window_close_policy();
                if ctx.residency.should_restore_on_tray_activate(policy) {
                    ctx.set_pacer_visible(true);
                    ctx.was_suspended = false;
                    ctx.frame_dropped = true;
                    ctx.runtime.invalidate();
                    true
                } else {
                    false
                }
            });
            if restored {
                self.registry.set_visible(id, true);
            }
        }
        if self.pending_app_exit || self.should_exit_windowless_now() {
            self.invoke_all_on_app_exit();
            return true;
        }
        false
    }

    /// 无头推进指定窗口的自定义托盘菜单请求排空与认领仲裁（供 L2 集成测试使用）。
    ///
    /// `prepare_ok` 为 `false` 时模拟弹窗/渲染准备失败并验证 0ms 退票回退原生路径。
    pub fn step_custom_tray_menu_headless(
        &mut self,
        id: WindowId,
        prepare_ok: bool,
    ) -> Vec<TrayCustomMenuPresentResult> {
        let Some(ctx) = self.registry.get(id) else {
            return Vec::new();
        };
        let requests = ctx.runtime.drain_custom_menu_requests();
        let mut results = Vec::with_capacity(requests.len());
        let host = ctx.runtime.tray_host();
        for request in requests {
            let res =
                self.tray_menu_host
                    .present_request(&host, request, |_rect, _desc, _theme| {
                        if prepare_ok {
                            Ok(())
                        } else {
                            Err("headless tray menu surface prepare failed".to_owned())
                        }
                    });
            if matches!(res, TrayCustomMenuPresentResult::PresentedCustom { .. }) {
                self.tray_menu_owner = Some(id);
            }
            results.push(res);
        }
        results
    }

    /// 只读访问多窗口协调器托管的自绘 Fluent 托盘菜单宿主状态机。
    #[must_use]
    pub const fn tray_menu_host(&self) -> &TrayCustomMenuHost {
        &self.tray_menu_host
    }

    /// 可变访问多窗口协调器托管的自绘 Fluent 托盘菜单宿主状态机。
    pub fn tray_menu_host_mut(&mut self) -> &mut TrayCustomMenuHost {
        &mut self.tray_menu_host
    }

    /// 无头派发窗口移动事件至指定窗口，同步几何与非最大化普通矩形。
    pub fn dispatch_window_moved(&mut self, id: WindowId, x: i32, y: i32) {
        if let Some(ctx) = self.registry.get_mut(id) {
            let maximized = ctx.runtime.context().window_maximized;
            ctx.screen_origin = (x, y);
            ctx.outer_bounds.x = x;
            ctx.outer_bounds.y = y;
            if !maximized {
                ctx.set_normal_bounds(Some(ctx.outer_bounds));
            }
            ctx.runtime.set_window_screen_origin((x, y), id);
            ctx.runtime.set_window_outer_bounds(ctx.outer_bounds);
            let _ = ctx.runtime.window_moved(x, y);
        }
        self.sync_all_window_geometries_to_runtimes();
    }

    /// 按严格回收顺序关闭并移除指定窗口；若无任何 `Standard` 窗口存活则级联关闭全部浮窗并释放共享 GPU。
    /// 同步多窗口 DevTools 协调态：
    /// 1. 禁止 `Ghost` 窗口内部开启停靠 DevTools；
    /// 2. 向全部已开启 DevTools 的窗口同步可检查目标窗口列表；
    /// 3. 处理独立 DevTools 窗口发起的目标窗口切换请求并平滑迁移绑定；
    /// 4. 回收已退出 `Undocked` 或关闭检查器的独立 DevTools 窗口表面。
    fn sync_devtools_coordination(&mut self) {
        // 1. Ghost 窗口禁止在内部打开停靠 DevTools。
        for slot in self.registry.iter_mut() {
            if slot.context.config.role == WindowRole::Ghost
                && slot.context.runtime.inspector().enabled()
                && slot.context.runtime.devtools_state().dock.is_docked()
            {
                slot.context.runtime.inspector_mut().close();
            }
        }

        // 2. 构造全部存活目标窗口列表（标准窗与幽灵窗均纳入并标注 `is_ghost`）。
        let targets: Vec<unbound_devtools::DevToolsTargetWindow> = self
            .registry
            .iter()
            .map(|slot| unbound_devtools::DevToolsTargetWindow {
                id: slot.id.0,
                title: slot.context.config.title.clone(),
                is_active: self.focused_window_id == Some(slot.id),
                is_ghost: slot.context.config.role == WindowRole::Ghost,
            })
            .collect();

        let mut switch_requests: Vec<(WindowId, WindowId)> = Vec::new();
        for slot in self.registry.iter_mut() {
            if slot.context.runtime.inspector().enabled() {
                slot.context
                    .runtime
                    .set_devtools_target_windows(targets.clone(), slot.id.0);
                if let Some(next_raw) = slot.context.runtime.take_devtools_target_switch_request() {
                    let next_id = WindowId(next_raw);
                    if next_id != slot.id {
                        switch_requests.push((slot.id, next_id));
                    }
                }
            }
        }

        // 3. 平滑迁移独立 DevTools 窗口绑定至新目标宿主窗口。
        for (old_host, new_host) in switch_requests {
            if self.registry.get(new_host).is_none() {
                continue;
            }
            if let Some(mut surf) = self.devtools_windows.remove(&old_host) {
                surf.wait_all_in_flight_and_unbind_preview();
                if let Some(old_ctx) = self.registry.get_mut(old_host) {
                    old_ctx.runtime.inspector_mut().close();
                    old_ctx.runtime.reset_undocked_devtools_accessibility();
                }
                // 若新目标原本已绑定独立 DevTools 窗口，先销毁旧窗口避免重复。
                if let Some(mut existing) = self.devtools_windows.remove(&new_host) {
                    existing.wait_all_in_flight_and_unbind_preview();
                    let existing_dt_id = existing.window_id();
                    self.devtools_window_to_target.remove(&existing_dt_id);
                    #[cfg(feature = "control-plane")]
                    if let Some(ref gw) = self.control_gateway {
                        gw.unbind_undocked_devtools_host(existing_dt_id.0);
                    }
                    existing.destroy();
                    self.pending_window_close_requests.push(existing_dt_id);
                }
                if let Some(new_ctx) = self.registry.get_mut(new_host) {
                    new_ctx.runtime.devtools_state_mut().dock =
                        unbound_devtools::DevToolsDockSide::Undocked;
                    new_ctx.runtime.inspector_mut().set_enabled(true);
                    new_ctx.runtime.reset_undocked_devtools_accessibility();
                    new_ctx
                        .runtime
                        .set_devtools_target_windows(targets.clone(), new_host.0);
                    new_ctx.note_pending_pacer_activity();
                }
                let dt_wid = surf.window_id();
                surf.mark_dirty();
                self.devtools_windows.insert(new_host, surf);
                self.devtools_window_to_target.insert(dt_wid, new_host);
                #[cfg(feature = "control-plane")]
                if let Some(ref gw) = self.control_gateway {
                    gw.bind_undocked_devtools_host(dt_wid.0, new_host.0);
                }
            }
        }

        // 4. 回收不再需要独立 DevTools 窗口的宿主绑定。
        let stale_hosts: Vec<WindowId> = self
            .devtools_windows
            .keys()
            .copied()
            .filter(|host_id| {
                self.registry
                    .get(*host_id)
                    .is_none_or(|ctx| !ctx.runtime.devtools_wants_undocked_window())
            })
            .collect();
        for host_id in stale_hosts {
            if let Some(mut surf) = self.devtools_windows.remove(&host_id) {
                surf.wait_all_in_flight_and_unbind_preview();
                let dt_wid = surf.window_id();
                self.devtools_window_to_target.remove(&dt_wid);
                #[cfg(feature = "control-plane")]
                if let Some(ref gw) = self.control_gateway {
                    gw.unbind_undocked_devtools_host(dt_wid.0);
                }
                surf.destroy();
                self.pending_window_close_requests.push(dt_wid);
            }
            if let Some(ctx) = self.registry.get_mut(host_id) {
                ctx.runtime.reset_undocked_devtools_accessibility();
            }
        }
        self.pending_devtools_creations.retain(|host_id| {
            self.registry
                .get(*host_id)
                .is_some_and(|ctx| ctx.runtime.devtools_wants_undocked_window())
        });
    }

    pub fn close_window(&mut self, id: WindowId) -> bool {
        let will_exit_process = self.registry.get(id).is_some()
            && !self
                .registry
                .iter()
                .any(|slot| slot.id != id && slot.context.config.role == WindowRole::Standard);
        if will_exit_process {
            self.invoke_all_on_app_exit();
        }
        if let Some(mut devtools_surf) = self.devtools_windows.remove(&id) {
            devtools_surf.wait_all_in_flight_and_unbind_preview();
            let dt_wid = devtools_surf.window_id();
            self.devtools_window_to_target.remove(&dt_wid);
            #[cfg(feature = "control-plane")]
            if let Some(ref gw) = self.control_gateway {
                gw.unbind_undocked_devtools_host(dt_wid.0);
            }
            devtools_surf.destroy();
            self.pending_window_close_requests.push(dt_wid);
        }
        self.pending_devtools_creations
            .retain(|&host_id| host_id != id);
        let _ = self.floating_host.unregister(id);
        self.pending_floating_live_syncs.remove(&id);
        self.pending_shield_syncs.remove(&id);
        self.window_opacities.remove(&id);
        self.window_visual_stealth.remove(&id);
        self.window_click_through.remove(&id);
        self.pending_window_activations.retain(|&wid| wid != id);
        self.geometries_dirty = true;
        let owner_to_notify = self.floating_window_owners.remove(&id);
        if self.focused_window_id == Some(id) {
            self.focused_window_id = None;
        }
        self.remove_from_mru(id);
        let Some(mut ctx) = self.registry.remove(id) else {
            return false;
        };
        if let Some(owner_id) = owner_to_notify {
            if owner_id != id {
                if let Some(owner_ctx) = self.registry.get_mut(owner_id) {
                    let _ = owner_ctx
                        .runtime
                        .dispatch(crate::AppEvent::FloatingWindowClosed { id });
                    owner_ctx.note_pending_pacer_activity();
                }
            }
        }
        for action in ctx.popup_host.close_for_owner(id) {
            if let unbound_platform::PopupSyncAction::Close { id: popup_id, .. } = action {
                self.pending_popup_closes.push(popup_id);
            }
        }
        ctx.destroy_vulkan();
        drop(ctx);

        // 绝不将 Ghost 提升为主窗口；若不再有 Standard 窗口存活，级联关闭所有剩余浮窗。
        let next_standard = self
            .registry
            .iter()
            .find(|slot| slot.context.config.role == WindowRole::Standard)
            .map(|slot| slot.id);
        if let Some(std_id) = next_standard {
            if let Some(primary_id) = self.registry.primary() {
                if self
                    .registry
                    .get(primary_id)
                    .is_some_and(|c| c.config.role == WindowRole::Ghost)
                {
                    let _ = self.registry.set_primary(std_id);
                }
            }
        } else if !self.registry.is_empty() {
            let remaining_ids: Vec<WindowId> = self.registry.iter().map(|slot| slot.id).collect();
            for rem_id in remaining_ids {
                if let Some(mut devtools_surf) = self.devtools_windows.remove(&rem_id) {
                    devtools_surf.wait_all_in_flight_and_unbind_preview();
                    let dt_wid = devtools_surf.window_id();
                    self.devtools_window_to_target.remove(&dt_wid);
                    #[cfg(feature = "control-plane")]
                    if let Some(ref gw) = self.control_gateway {
                        gw.unbind_undocked_devtools_host(dt_wid.0);
                    }
                    devtools_surf.destroy();
                    self.pending_window_close_requests.push(dt_wid);
                }
                self.pending_devtools_creations
                    .retain(|&host_id| host_id != rem_id);
                let _ = self.floating_host.unregister(rem_id);
                self.pending_floating_live_syncs.remove(&rem_id);
                self.pending_shield_syncs.remove(&rem_id);
                if self.focused_window_id == Some(rem_id) {
                    self.focused_window_id = None;
                }
                self.remove_from_mru(rem_id);
                if let Some(mut rem_ctx) = self.registry.remove(rem_id) {
                    for action in rem_ctx.popup_host.close_for_owner(rem_id) {
                        if let unbound_platform::PopupSyncAction::Close { id: popup_id, .. } =
                            action
                        {
                            self.pending_popup_closes.push(popup_id);
                        }
                    }
                    rem_ctx.destroy_vulkan();
                    drop(rem_ctx);
                    self.pending_window_close_requests.push(rem_id);
                }
            }
        }

        if self.registry.is_empty() {
            self.release_shared_gpu();
        } else {
            self.sync_all_window_geometries_to_runtimes();
        }
        true
    }

    fn apply_floating_command_state(&mut self, cmd: &WindowCommand) {
        match cmd {
            WindowCommand::UpdateFloatingPolicy { id, policy } => {
                if let Some(eff) = self.floating_host.update_policy(*id, *policy) {
                    if let Some(target_ctx) = self.registry.get_mut(*id) {
                        target_ctx.config.floating_policy = *policy;
                        target_ctx
                            .runtime
                            .sync_window_always_on_top(eff.always_on_top);
                    }
                    let sync = self.pending_floating_live_syncs.entry(*id).or_default();
                    sync.topmost = Some(eff.always_on_top);
                    sync.click_through = Some(eff.click_through);
                }
            }
            WindowCommand::SetWindowVisibleNoActivate { id, visible } => {
                let _ = self.set_target_window_visible(*id, *visible);
            }
            WindowCommand::SetWindowAlwaysOnTop { id, topmost } => {
                if let Some(eff_topmost) = self.floating_host.set_always_on_top(*id, *topmost) {
                    if let Some(target_ctx) = self.registry.get_mut(*id) {
                        target_ctx.config.floating_policy.always_on_top = *topmost;
                        target_ctx.runtime.sync_window_always_on_top(eff_topmost);
                    }
                    let sync = self.pending_floating_live_syncs.entry(*id).or_default();
                    sync.topmost = Some(eff_topmost);
                } else if let Some(target_ctx) = self.registry.get_mut(*id) {
                    // Standard windows are not registered in FloatingHost but still support
                    // runtime always-on-top subject to platform capabilities.
                    let eff_topmost =
                        *topmost && self.floating_host.capabilities().supports_topmost;
                    target_ctx.config.floating_policy.always_on_top = *topmost;
                    target_ctx.runtime.sync_window_always_on_top(eff_topmost);
                    let sync = self.pending_floating_live_syncs.entry(*id).or_default();
                    sync.topmost = Some(eff_topmost);
                }
            }
            WindowCommand::SetWindowClickThrough { id, click_through } => {
                if let Some(eff_ct) = self.floating_host.set_click_through(*id, *click_through) {
                    if let Some(target_ctx) = self.registry.get_mut(*id) {
                        target_ctx.config.floating_policy.click_through = *click_through;
                    }
                    let sync = self.pending_floating_live_syncs.entry(*id).or_default();
                    sync.click_through = Some(eff_ct);
                }
            }
            WindowCommand::SetWindowOuterRect { id, rect } => {
                let supports_global = self
                    .floating_host
                    .capabilities()
                    .supports_global_positioning;
                if self.floating_host.get(*id).is_some() {
                    let target_rect = if supports_global && !self.headless_work_areas.is_empty() {
                        let monitor_bounds: Vec<unbound_platform::MonitorBounds> = self
                            .headless_work_areas
                            .iter()
                            .map(|m| unbound_platform::MonitorBounds {
                                monitor_rect: m.monitor_bounds,
                                work_area: m.work_area,
                                scale_factor: m.scale_factor,
                                is_primary: m.is_primary,
                            })
                            .collect();
                        if unbound_platform::is_rect_contained_in_work_areas(*rect, &monitor_bounds)
                        {
                            *rect
                        } else {
                            let area = self.select_work_area_for_rect(*rect);
                            clamp_rect_to_work_area(*rect, area.work_area)
                        }
                    } else {
                        *rect
                    };
                    if let Some(applied) = self.floating_host.set_outer_rect(*id, target_rect) {
                        self.geometries_dirty = true;
                        if supports_global {
                            let sync = self.pending_floating_live_syncs.entry(*id).or_default();
                            sync.outer_rect = Some(applied);
                        }
                    }
                } else if let Some(applied) =
                    self.apply_headless_standard_outer_rect(*id, *rect, true, true)
                {
                    if supports_global {
                        let sync = self.pending_floating_live_syncs.entry(*id).or_default();
                        sync.outer_rect = Some(applied);
                    }
                }
            }
            WindowCommand::SnapFloatingWindow {
                id,
                desired,
                snap_threshold,
            } => {
                let area = self.select_work_area_for_rect(*desired);
                let snap = solve_edge_snap(*desired, area.work_area, *snap_threshold);
                if self
                    .floating_host
                    .set_snap_anchor(*id, snap.rect, Some(snap.anchor))
                    && self
                        .floating_host
                        .capabilities()
                        .supports_global_positioning
                {
                    let sync = self.pending_floating_live_syncs.entry(*id).or_default();
                    sync.outer_rect = Some(snap.rect);
                }
            }
            WindowCommand::SetWindowFullscreen { id, fullscreen } => {
                let _ = self.set_fullscreen(*id, *fullscreen);
            }
            _ => {}
        }
    }

    /// 在无头模式下将标准窗外框矩形写回虚拟窗口状态，同时同步目标显示器 DPI、尺寸约束与视口。
    fn apply_headless_standard_outer_rect(
        &mut self,
        id: WindowId,
        rect: ScreenRect,
        apply_constraints: bool,
        update_normal_bounds: bool,
    ) -> Option<ScreenRect> {
        let supports_global = self
            .floating_host
            .capabilities()
            .supports_global_positioning;
        let current_bounds = self.registry.get(id)?.outer_bounds();
        let target_x = if supports_global {
            rect.x
        } else {
            current_bounds.x
        };
        let target_y = if supports_global {
            rect.y
        } else {
            current_bounds.y
        };

        let target_scale = if !self.headless_work_areas.is_empty() {
            let probe = ScreenRect::new(target_x, target_y, rect.width.max(1), rect.height.max(1));
            let area = self.select_work_area_for_rect(probe);
            let s = area.scale_factor as f32;
            (s.is_finite() && s > 0.0).then_some(s)
        } else {
            None
        };

        let ctx = self.registry.get_mut(id)?;
        if let Some(scale) = target_scale {
            ctx.os_scale = scale;
        }
        let (clamped_w, clamped_h) = if apply_constraints {
            ctx.clamp_physical_size(rect.width, rect.height)
        } else {
            (rect.width.max(1), rect.height.max(1))
        };
        let applied = ScreenRect::new(target_x, target_y, clamped_w, clamped_h);
        ctx.set_screen_origin((applied.x, applied.y));
        ctx.set_outer_bounds(applied);
        ctx.runtime
            .set_window_screen_origin((applied.x, applied.y), id);
        ctx.runtime.set_window_outer_bounds(applied);
        ctx.runtime.sync_physical_viewport(
            Vec2::new(applied.width as f32, applied.height as f32),
            ctx.os_scale,
        );
        if update_normal_bounds && !ctx.runtime.is_maximized() {
            ctx.set_normal_bounds(Some(applied));
        }
        self.geometries_dirty = true;
        Some(applied)
    }

    fn flush_shield_live_sync(
        &mut self,
        id: WindowId,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) {
        let Some(sync) = self.pending_shield_syncs.remove(&id) else {
            return;
        };
        let mut hid_window = false;
        if let Some(ctx) = self.registry.get_mut(id) {
            if let Some(policy) = sync.policy {
                ctx.content_shield.set_policy(policy);
                window.set_content_shield_policy(policy);
            }
            if let Some(active) = sync.active {
                if sync.cloak_and_mark_needs_clean_present
                    || sync.immediate_cloak_hide
                    || sync.arm_cloaked_reveal.is_some()
                {
                    ctx.content_shield.set_cloaked(true);
                    window.set_dwm_cloaked(true);
                    window.set_needs_clean_present_before_uncloak(true);
                }
                let _ = ctx.apply_content_shield_active(active, sync.iconic_spec, state, window);
            } else if let Some(spec) = sync.iconic_spec {
                ctx.content_shield.set_iconic_spec(spec);
                window.set_iconic_placeholder_spec(spec);
            }
            if sync.immediate_cloak_hide {
                ctx.apply_immediate_cloak_hide(state, window);
                hid_window = true;
            } else if let Some(activate_foreground) = sync.arm_cloaked_reveal {
                let _ = ctx.arm_deferred_reveal(state, window, activate_foreground);
            }
        }
        if hid_window {
            self.registry.set_visible(id, false);
            if self.focused_window_id == Some(id) {
                self.focused_window_id = None;
            }
            self.geometries_dirty = true;
        }
    }

    fn flush_floating_live_sync(&mut self, id: WindowId, window: &NativeWindow) {
        let Some(sync) = self.pending_floating_live_syncs.remove(&id) else {
            return;
        };
        unbound_platform::apply_floating_live_sync(window, sync);
    }

    /// 定向设置任意目标窗口（含 `Standard` 实时拆出真窗与浮窗）的屏幕物理外框左上角坐标。
    ///
    /// 同步更新内存几何并写入跨窗运行期同步队列，由平台事件泵末尾以无激活方式驱动原生窗口紧跟光标。
    pub fn set_target_window_outer_position(&mut self, target: WindowId, x: i32, y: i32) -> bool {
        let updated_rect = if let Some(state) = self.floating_host.get(target) {
            let rect = ScreenRect::new(x, y, state.outer_rect.width, state.outer_rect.height);
            let applied = self
                .floating_host
                .set_outer_rect(target, rect)
                .unwrap_or(rect);
            if let Some(ctx) = self.registry.get_mut(target) {
                ctx.set_screen_origin((applied.x, applied.y));
                ctx.set_outer_bounds(applied);
                ctx.runtime
                    .set_window_screen_origin((applied.x, applied.y), target);
                ctx.runtime.set_window_outer_bounds(applied);
            }
            applied
        } else if let Some(ctx) = self.registry.get_mut(target) {
            let mut bounds = ctx.outer_bounds();
            bounds.x = x;
            bounds.y = y;
            ctx.set_screen_origin((x, y));
            ctx.set_outer_bounds(bounds);
            ctx.runtime.set_window_screen_origin((x, y), target);
            ctx.runtime.set_window_outer_bounds(bounds);
            bounds
        } else {
            return false;
        };
        self.geometries_dirty = true;
        if self
            .floating_host
            .capabilities()
            .supports_global_positioning
        {
            let sync = self.pending_floating_live_syncs.entry(target).or_default();
            sync.outer_rect = Some(updated_rect);
        }
        true
    }

    /// 定向设置任意目标窗口（含 `Standard` 副窗、浮窗与 `WindowRole::Ghost` 幽灵窗）的无激活可见性。
    ///
    /// - 普通未启用内容护盾的窗口保持零 Cloak、零额外帧延迟路径，直接排入 `FloatingLiveSync::visible`；
    /// - 护盾激活或需净帧门控（`requires_cloak_before_reveal()`）的目标窗口复显时，废除直接显窗捷径，
    ///   统一收口至 `CloakBeforeReveal` 状态机并在同步队列中清除 `visible`，仅驱动净帧重绘。
    pub fn set_target_window_visible(&mut self, target: WindowId, visible: bool) -> bool {
        let in_floating = self.floating_host.set_visible(target, visible);
        let in_registry = self.registry.get(target).is_some();
        if !in_floating && !in_registry {
            return false;
        }
        let route_via_cloak_before_reveal = visible
            && self
                .registry
                .get(target)
                .is_some_and(|ctx| ctx.content_shield.requires_cloak_before_reveal());
        if route_via_cloak_before_reveal {
            if let Some(target_ctx) = self.registry.get_mut(target) {
                let now = Instant::now();
                let buffer_count = target_ctx.swapchain_image_count();
                let non_minimized_recovery = target_ctx.residency.is_visible()
                    || target_ctx.content_shield.needs_swapchain_recreate();
                let _ = target_ctx.deferred_hide.cancel();
                target_ctx.content_shield.arm_cloak_before_reveal(
                    now,
                    buffer_count,
                    non_minimized_recovery,
                );
                if target_ctx.content_shield.needs_swapchain_recreate() {
                    target_ctx.swapchain_dirty = true;
                }
                let _ = target_ctx
                    .deferred_reveal
                    .request_cloaked_reveal(false, true);
                target_ctx.set_pacer_visible(true);
                target_ctx.set_pacer_occluded(false);
                target_ctx.set_pacer_minimized(false);
                target_ctx.was_suspended = false;
                target_ctx.frame_dropped = true;
                target_ctx.note_pending_pacer_immediate();
                target_ctx.runtime.mark(crate::DirtyFlags::ALL);
                target_ctx.snap_theme_to_current_context();
            }
            self.geometries_dirty = true;
            let float_sync = self.pending_floating_live_syncs.entry(target).or_default();
            float_sync.visible = None;
            float_sync.request_redraw = true;
            let shield_sync = self.pending_shield_syncs.entry(target).or_default();
            shield_sync.immediate_cloak_hide = false;
            shield_sync.arm_cloaked_reveal = Some(false);
            return true;
        }

        self.registry.set_visible(target, visible);
        if let Some(target_ctx) = self.registry.get_mut(target) {
            let _ = target_ctx.deferred_hide.cancel();
            if !visible {
                target_ctx.deferred_show_on_first_frame = false;
                let _ = target_ctx.deferred_reveal.cancel();
                if target_ctx.content_shield.is_active() {
                    target_ctx
                        .content_shield
                        .set_needs_clean_present_before_uncloak(true);
                }
            }
            target_ctx.set_pacer_visible(visible);
            target_ctx.residency.set_visible(visible);
            if visible {
                target_ctx.set_pacer_occluded(false);
                target_ctx.set_pacer_minimized(false);
                target_ctx.note_pending_pacer_immediate();
                target_ctx.runtime.mark(crate::DirtyFlags::ALL);
            } else {
                target_ctx.was_suspended = true;
            }
        }
        self.geometries_dirty = true;
        let sync = self.pending_floating_live_syncs.entry(target).or_default();
        sync.visible = Some(visible);
        true
    }

    /// 定向对任意目标窗口（含主窗、副窗、浮窗与 `WindowRole::Ghost`）执行零延迟同步 Cloak 瞬隐。
    pub fn hide_target_window_after_immediate_cloak(&mut self, target: WindowId) -> bool {
        let in_floating = self.floating_host.set_visible(target, false);
        let in_registry = self.registry.get(target).is_some();
        if !in_floating && !in_registry {
            return false;
        }
        if let Some(target_ctx) = self.registry.get_mut(target) {
            let _ = target_ctx.deferred_reveal.cancel();
            let _ = target_ctx.deferred_hide.cancel();
            target_ctx.content_shield.on_immediate_cloak_hide();
            target_ctx.set_pacer_visible(false);
            target_ctx.residency.set_visible(false);
            target_ctx.was_suspended = true;
        }
        self.registry.set_visible(target, false);
        if self.focused_window_id == Some(target) {
            self.focused_window_id = None;
        }
        self.pending_window_activations.retain(|&id| id != target);
        if let Some(float_sync) = self.pending_floating_live_syncs.get_mut(&target) {
            float_sync.visible = None;
        }
        let shield_sync = self.pending_shield_syncs.entry(target).or_default();
        shield_sync.arm_cloaked_reveal = None;
        shield_sync.immediate_cloak_hide = true;
        self.geometries_dirty = true;
        true
    }

    /// 定向设置任意目标窗口的内容护盾策略并同步排入原生层队列。
    pub fn set_target_content_shield_policy(
        &mut self,
        target: WindowId,
        policy: unbound_platform::WindowContentShieldPolicy,
    ) -> bool {
        let Some(target_ctx) = self.registry.get_mut(target) else {
            return false;
        };
        target_ctx.content_shield.set_policy(policy);
        self.pending_shield_syncs.entry(target).or_default().policy = Some(policy);
        true
    }

    /// 定向切换任意目标窗口的内容护盾激活态（可选同步 Iconic 占位规格）并排入原生层队列。
    pub fn set_target_content_shield_active(
        &mut self,
        target: WindowId,
        active: bool,
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
    ) -> bool {
        let Some(target_ctx) = self.registry.get_mut(target) else {
            return false;
        };
        let cloaked_inactive_or_obscured =
            target_ctx.apply_content_shield_active_headless(active, iconic_placeholder);
        let resolved_spec = iconic_placeholder
            .or_else(|| active.then_some(target_ctx.content_shield.iconic_spec()));
        let entry = self.pending_shield_syncs.entry(target).or_default();
        if let Some(spec) = resolved_spec {
            entry.iconic_spec = Some(spec);
        }
        entry.active = Some(active);
        if cloaked_inactive_or_obscured {
            entry.cloak_and_mark_needs_clean_present = true;
        }
        true
    }

    /// 定向设置任意目标窗口的缩略图占位视觉规格并同步排入原生层队列。
    pub fn set_target_content_shield_iconic_spec(
        &mut self,
        target: WindowId,
        spec: unbound_platform::IconicPlaceholderSpec,
    ) -> bool {
        let Some(target_ctx) = self.registry.get_mut(target) else {
            return false;
        };
        target_ctx.content_shield.set_iconic_spec(spec);
        self.pending_shield_syncs
            .entry(target)
            .or_default()
            .iconic_spec = Some(spec);
        true
    }

    /// 无头模拟处理目标窗口的 `PlatformEvent::MinimizeRequested` 拦截请求。
    pub fn handle_minimize_requested_headless(&mut self, id: WindowId) -> bool {
        let Some(ctx) = self.registry.get_mut(id) else {
            return false;
        };
        if !(ctx.content_shield.policy().intercept_nc_minimize_button
            || ctx.content_shield.is_active())
        {
            return false;
        }
        let currently_visible = ctx.residency.is_visible();
        let now = Instant::now();
        let _ = ctx.deferred_reveal.cancel();
        let armed = ctx.deferred_hide.request_minimize(currently_visible, now);
        if armed {
            ctx.set_pacer_visible(true);
            ctx.set_pacer_occluded(false);
            ctx.set_pacer_minimized(false);
            ctx.was_suspended = false;
            ctx.frame_dropped = true;
            ctx.runtime.invalidate();
            ctx.note_pending_pacer_immediate();
        }
        armed
    }

    /// 定向切换任意目标窗口的保捕获视觉隐身状态（绝不调用 `SW_HIDE` 破坏源窗鼠标捕获）。
    ///
    /// 进入隐身时保持窗口在 OS 中 `visible = true` 并排入 `FloatingLiveSync::visual_stealth = Some(true)`，
    /// 退出隐身时幂等恢复并唤醒立即重绘；同时更新离屏状态表供 L1 仿真测试校验。
    pub fn set_target_window_visual_stealth(&mut self, target: WindowId, stealth: bool) -> bool {
        let in_floating = self.floating_host.get(target).is_some();
        let in_registry = self.registry.get(target).is_some();
        if !in_floating && !in_registry {
            return false;
        }
        self.window_visual_stealth.insert(target, stealth);
        if !stealth && let Some(target_ctx) = self.registry.get_mut(target) {
            target_ctx.note_pending_pacer_immediate();
            target_ctx.runtime.mark(crate::DirtyFlags::ALL);
        }
        self.geometries_dirty = true;
        let sync = self.pending_floating_live_syncs.entry(target).or_default();
        sync.visual_stealth = Some(stealth);
        if !stealth {
            sync.request_redraw = true;
        }
        true
    }

    /// 定向设置任意目标窗口的保捕获视觉不透明度（`0.0..=1.0`，绝不触发 `SW_HIDE` 破坏鼠标捕获）。
    ///
    /// 当 `opacity >= 1.0` 时幂等恢复完全不透明（`alpha = 255`）并清理不透明度覆写表；
    /// 否则写入 `window_opacities` 并通过 `FloatingLiveSync::visual_alpha` 下发至平台层。
    pub fn set_target_window_visual_opacity(&mut self, target: WindowId, opacity: f32) -> bool {
        let in_floating = self.floating_host.get(target).is_some();
        let in_registry = self.registry.get(target).is_some();
        if !in_floating && !in_registry {
            return false;
        }
        let clamped = if opacity.is_finite() {
            opacity.clamp(0.05, 1.0)
        } else {
            1.0
        };
        let alpha_u8 = (clamped * 255.0).round().clamp(0.0, 255.0) as u8;
        if alpha_u8 == 255 {
            self.window_opacities.remove(&target);
        } else {
            self.window_opacities.insert(target, clamped);
        }
        if let Some(target_ctx) = self.registry.get_mut(target) {
            target_ctx.note_pending_pacer_immediate();
            target_ctx.runtime.mark(crate::DirtyFlags::ALL);
        }
        let sync = self.pending_floating_live_syncs.entry(target).or_default();
        sync.visual_alpha = Some(alpha_u8);
        sync.request_redraw = true;
        true
    }

    /// 定向切换任意目标窗口（含 `Standard` 阶段 1 临时活窗与浮窗）的鼠标穿透状态。
    ///
    /// 同步记录到离屏状态表并写入跨窗运行期同步队列，由真实事件循环分派至 `NativeWindow::set_click_through`。
    pub fn set_target_window_click_through(
        &mut self,
        target: WindowId,
        click_through: bool,
    ) -> bool {
        let in_floating = self.floating_host.get(target).is_some();
        let in_registry = self.registry.get(target).is_some();
        if !in_floating && !in_registry {
            return false;
        }
        let eff_ct = self
            .floating_host
            .set_click_through(target, click_through)
            .unwrap_or(click_through);
        self.window_click_through.insert(target, eff_ct);
        if let Some(target_ctx) = self.registry.get_mut(target) {
            target_ctx.config.floating_policy.click_through = eff_ct;
        }
        self.geometries_dirty = true;
        let sync = self.pending_floating_live_syncs.entry(target).or_default();
        sync.click_through = Some(eff_ct);
        true
    }

    /// 只读查询指定窗口当前是否处于保捕获视觉隐身状态（供 L1 离屏仿真测试与宿主校验）。
    #[must_use]
    pub fn window_visual_stealth(&self, id: WindowId) -> Option<bool> {
        if self.registry.get(id).is_none() && self.floating_host.get(id).is_none() {
            return None;
        }
        Some(
            self.window_visual_stealth
                .get(&id)
                .copied()
                .unwrap_or(false),
        )
    }

    /// 只读查询指定窗口当前是否开启定向鼠标穿透（供 L1 离屏仿真测试与宿主校验）。
    #[must_use]
    pub fn window_click_through(&self, id: WindowId) -> Option<bool> {
        if let Some(&ct) = self.window_click_through.get(&id) {
            return Some(ct);
        }
        if let Some(state) = self.floating_host.get(id) {
            return Some(state.effective_policy.click_through);
        }
        self.registry
            .get(id)
            .map(|ctx| ctx.config.floating_policy.click_through)
    }

    /// 定向激活目标窗口并将其置顶到前台（用于无激活拆出真窗在松手落定后正式获焦）。
    ///
    /// 若目标窗口处于内容护盾净帧恢复门控中（`requires_cloak_before_reveal()`）且当前不可见或正在等待复显，
    /// 则统一经由 `CloakBeforeReveal` 延后至净帧提交后再显窗并激活，防止暴露陈旧缓冲帧。
    pub fn activate_target_window(&mut self, target: WindowId) -> bool {
        let route_via_cloak = self.registry.get(target).is_some_and(|ctx| {
            ctx.content_shield.requires_cloak_before_reveal()
                && (!ctx.residency.is_visible() || ctx.deferred_reveal.is_pending())
        });
        let Some(target_ctx) = self.registry.get_mut(target) else {
            return false;
        };
        let _ = target_ctx.deferred_hide.cancel();
        if route_via_cloak {
            let now = Instant::now();
            let buffer_count = target_ctx.swapchain_image_count();
            let non_minimized_recovery = target_ctx.residency.is_visible()
                || target_ctx.content_shield.needs_swapchain_recreate();
            target_ctx.content_shield.arm_cloak_before_reveal(
                now,
                buffer_count,
                non_minimized_recovery,
            );
            if target_ctx.content_shield.needs_swapchain_recreate() {
                target_ctx.swapchain_dirty = true;
            }
            let _ = target_ctx
                .deferred_reveal
                .request_cloaked_reveal(true, true);
            target_ctx.set_pacer_visible(true);
            target_ctx.set_pacer_occluded(false);
            target_ctx.set_pacer_minimized(false);
            target_ctx.was_suspended = false;
            target_ctx.frame_dropped = true;
            target_ctx.note_pending_pacer_immediate();
            target_ctx.runtime.mark(crate::DirtyFlags::ALL);
            target_ctx.snap_theme_to_current_context();
            let shield_sync = self.pending_shield_syncs.entry(target).or_default();
            shield_sync.immediate_cloak_hide = false;
            shield_sync.arm_cloaked_reveal = Some(true);
            self.geometries_dirty = true;
            return true;
        }
        target_ctx.set_pacer_visible(true);
        target_ctx.set_pacer_occluded(false);
        target_ctx.set_pacer_minimized(false);
        target_ctx.set_pacer_focused(true);
        target_ctx.note_pending_pacer_immediate();
        target_ctx.runtime.mark(crate::DirtyFlags::ALL);
        let _ = target_ctx.runtime.set_window_focused(true);
        self.registry.set_visible(target, true);
        if !self.is_window_no_activate(target) {
            self.focused_window_id = Some(target);
            self.record_window_activated(target);
        }
        if !self.pending_window_activations.contains(&target) {
            self.pending_window_activations.push(target);
        }
        self.geometries_dirty = true;
        true
    }

    /// 排空待激活置顶到前台的目标原生窗口 ID 队列。
    pub fn take_pending_window_activations(&mut self) -> Vec<WindowId> {
        core::mem::take(&mut self.pending_window_activations)
    }

    /// 排空待跨窗口同步到目标原生窗口的运行期热更新状态（如唤醒/定位休眠 `Ghost` 窗或拆出真窗）。
    pub fn take_pending_floating_syncs(&mut self) -> Vec<(WindowId, FloatingLiveSync)> {
        core::mem::take(&mut self.pending_floating_live_syncs)
            .into_iter()
            .collect()
    }

    /// 排空待跨窗口同步到目标原生窗口的内容护盾与 `CloakBeforeReveal` 状态队列。
    pub fn take_pending_shield_syncs(&mut self) -> Vec<(WindowId, PendingShieldLiveSync)> {
        core::mem::take(&mut self.pending_shield_syncs)
            .into_iter()
            .collect()
    }

    /// 排空指定窗口上下文产出的命令（无头安全路径：不依赖原生 `Window` 句柄）。
    ///
    /// 返回需要关闭的目标窗口 ID 列表。
    pub fn route_window_commands(&mut self, source_id: WindowId) -> Vec<WindowId> {
        self.route_window_commands_inner(source_id, true).0
    }

    /// 无头命令路由内部实现：委托 [`crate::window_host_core::dispatch_window_commands`]
    /// 统一执行 `allow_request_close` 防同帧重入护栏，并返回
    /// `(to_close, handled_close_or_hide)` 供 `ExitOnLastWindow` 策略判定是否需要默认关窗兜底。
    fn route_window_commands_inner(
        &mut self,
        source_id: WindowId,
        allow_request_close: bool,
    ) -> (Vec<WindowId>, bool) {
        struct MultiWindowHeadlessCommandAdapter<'a, A: Application> {
            coordinator: &'a mut MultiWindowCoordinator<A>,
            source_id: WindowId,
            to_close: &'a mut Vec<WindowId>,
            exit_app: &'a mut bool,
        }

        impl<A: Application> crate::window_host_core::WindowCommandHost
            for MultiWindowHeadlessCommandAdapter<'_, A>
        {
            fn drain_commands(&mut self) -> Vec<WindowCommand> {
                self.coordinator
                    .registry
                    .get_mut(self.source_id)
                    .map(|ctx| ctx.runtime.drain_window_commands())
                    .unwrap_or_default()
            }

            fn is_self_closing(&self) -> bool {
                self.to_close.contains(&self.source_id)
            }

            fn begin_request_close(&mut self) -> crate::window_host_core::RequestCloseActionResult {
                let visible_count = self.coordinator.visible_window_count();
                let has_live_tray = self.coordinator.has_live_tray();
                let policy_and_action =
                    self.coordinator
                        .registry
                        .get_mut(self.source_id)
                        .map(|ctx| {
                            let policy = ctx.runtime.window_close_policy();
                            let action = ctx.residency.handle_close_request(
                                policy,
                                visible_count,
                                has_live_tray,
                            );
                            if action == crate::CloseAction::HideToTray {
                                let _ = ctx.deferred_reveal.cancel();
                                let _ = ctx.deferred_hide.cancel();
                                ctx.set_pacer_visible(false);
                                ctx.was_suspended = true;
                            }
                            (policy, action)
                        });
                let Some((policy, action)) = policy_and_action else {
                    return crate::window_host_core::RequestCloseActionResult::Skipped;
                };
                match action {
                    crate::CloseAction::HideToTray => {
                        self.coordinator.registry.set_visible(self.source_id, false);
                        crate::window_host_core::RequestCloseActionResult::HiddenToTray {
                            explicit_visible: None,
                        }
                    }
                    crate::CloseAction::Exit => {
                        self.to_close.push(self.source_id);
                        crate::window_host_core::RequestCloseActionResult::Exit { exit_now: false }
                    }
                    crate::CloseAction::DispatchToApp => {
                        let stopped = self
                            .coordinator
                            .registry
                            .get_mut(self.source_id)
                            .is_some_and(|ctx| {
                                ctx.runtime.request_close_outcome().propagation
                                    == crate::Propagation::Stop
                            });
                        crate::window_host_core::RequestCloseActionResult::Dispatched {
                            policy,
                            stopped,
                        }
                    }
                }
            }

            fn should_abort_after_nested(&self) -> bool {
                self.coordinator.pending_app_exit
            }

            fn should_fallback_close(
                &self,
                policy: crate::WindowClosePolicy,
                stopped: bool,
                nested_handled_close_or_hide: bool,
            ) -> bool {
                policy != crate::WindowClosePolicy::Custom
                    && !stopped
                    && !nested_handled_close_or_hide
                    && self.coordinator.registry.get(self.source_id).is_some()
            }

            fn apply_fallback_close(&mut self) -> bool {
                self.to_close.push(self.source_id);
                false
            }

            fn dispatch_command(
                &mut self,
                cmd: WindowCommand,
            ) -> crate::window_host_core::CommandStepOutcome {
                let source_id = self.source_id;
                let mut handled_close_or_hide = false;
                match cmd {
                    WindowCommand::OpenWindow(mut config) => {
                        let _ = ensure_launch_token(&mut config);
                        self.coordinator
                            .pending_windows
                            .push_back(PendingWindowRequest::plain(config));
                    }
                    WindowCommand::OpenFloatingWindow { config, placement } => {
                        let mut resolved = self
                            .coordinator
                            .resolve_open_floating_config(config, placement);
                        let _ = ensure_launch_token(&mut resolved);
                        self.coordinator
                            .pending_windows
                            .push_back(PendingWindowRequest::floating(resolved, self.source_id, 0));
                    }
                    WindowCommand::OpenFloatingWindowWithTag {
                        config,
                        placement,
                        tag,
                    } => {
                        let mut resolved = self
                            .coordinator
                            .resolve_open_floating_config(config, placement);
                        let _ = ensure_launch_token(&mut resolved);
                        self.coordinator
                            .pending_windows
                            .push_back(PendingWindowRequest::floating(
                                resolved,
                                self.source_id,
                                tag,
                            ));
                    }
                    WindowCommand::CloseWindow(target)
                    | WindowCommand::CloseFloatingWindow(target) => {
                        handled_close_or_hide = true;
                        self.to_close.push(target);
                    }
                    WindowCommand::RequestClose => {}
                    WindowCommand::Close => {
                        handled_close_or_hide = true;
                        self.to_close.push(self.source_id);
                    }
                    WindowCommand::ExitApp => {
                        *self.exit_app = true;
                        return crate::window_host_core::CommandStepOutcome {
                            exit: false,
                            handled_close_or_hide: true,
                            explicit_visible: None,
                            stop_draining: true,
                        };
                    }
                    WindowCommand::SetThrottlePolicy(policy) => {
                        if let Some(ctx) = self.coordinator.registry.get_mut(self.source_id) {
                            ctx.set_pacer_throttle_policy(policy);
                        }
                    }
                    WindowCommand::SyncNativePopup { id, config } => {
                        if let Some(ctx) = self.coordinator.registry.get_mut(self.source_id) {
                            if ctx.popup_host.sync_popup(id, config).is_some() {
                                self.coordinator.pending_popup_syncs.push((id, config));
                            }
                        }
                    }
                    WindowCommand::CloseNativePopup { id } => {
                        if let Some(ctx) = self.coordinator.registry.get_mut(self.source_id) {
                            if ctx.popup_host.close_popup(id).is_some() {
                                self.coordinator.pending_popup_closes.push(id);
                            }
                        }
                    }
                    WindowCommand::SetAlwaysOnTop(topmost) => {
                        let cmd = WindowCommand::SetWindowAlwaysOnTop {
                            id: source_id,
                            topmost,
                        };
                        self.coordinator.apply_floating_command_state(&cmd);
                    }
                    WindowCommand::SetFullscreen(fullscreen) => {
                        let _ = self.coordinator.set_fullscreen(self.source_id, fullscreen);
                    }
                    cmd @ (WindowCommand::UpdateFloatingPolicy { .. }
                    | WindowCommand::SetWindowVisibleNoActivate { .. }
                    | WindowCommand::SetWindowAlwaysOnTop { .. }
                    | WindowCommand::SetWindowClickThrough { .. }
                    | WindowCommand::SetWindowOuterRect { .. }
                    | WindowCommand::SnapFloatingWindow { .. }
                    | WindowCommand::SetWindowFullscreen { .. }) => {
                        self.coordinator.apply_floating_command_state(&cmd);
                    }
                    WindowCommand::SetVisible(visible) => {
                        if !visible {
                            handled_close_or_hide = true;
                        }
                        let mut immediate_cloak_hide = false;
                        let mut armed_cloaked_reveal = false;
                        if let Some(ctx) = self.coordinator.registry.get_mut(self.source_id) {
                            let _ = ctx.deferred_hide.cancel();
                            if !visible {
                                let _ = ctx.deferred_reveal.cancel();
                                if ctx.content_shield.is_active() {
                                    ctx.content_shield.on_immediate_cloak_hide();
                                    immediate_cloak_hide = true;
                                }
                            } else if ctx.content_shield.requires_cloak_before_reveal() {
                                let non_min = ctx.content_shield.needs_swapchain_recreate();
                                ctx.content_shield.arm_cloak_before_reveal(
                                    Instant::now(),
                                    3,
                                    non_min,
                                );
                                let _ = ctx.deferred_reveal.request_cloaked_reveal(false, true);
                                armed_cloaked_reveal = true;
                            }
                            ctx.set_pacer_visible(visible);
                            ctx.residency.set_visible(visible);
                            if visible {
                                ctx.was_suspended = false;
                                ctx.frame_dropped = true;
                                ctx.runtime.invalidate();
                            } else {
                                ctx.was_suspended = true;
                            }
                        }
                        if immediate_cloak_hide {
                            self.coordinator
                                .pending_shield_syncs
                                .entry(self.source_id)
                                .or_default()
                                .immediate_cloak_hide = true;
                        } else if armed_cloaked_reveal {
                            self.coordinator
                                .pending_shield_syncs
                                .entry(self.source_id)
                                .or_default()
                                .arm_cloaked_reveal = Some(false);
                        }
                        self.coordinator
                            .registry
                            .set_visible(self.source_id, visible);
                    }
                    WindowCommand::HideAfterCleanPresent => {
                        handled_close_or_hide = true;
                        let mut stay_visible = false;
                        if let Some(ctx) = self.coordinator.registry.get_mut(self.source_id) {
                            let currently_visible = ctx.residency.is_visible();
                            let now = Instant::now();
                            let _ = ctx.deferred_reveal.cancel();
                            stay_visible = ctx.deferred_hide.request_hide(currently_visible, now);
                            if stay_visible {
                                ctx.set_pacer_visible(true);
                                ctx.set_pacer_occluded(false);
                                ctx.set_pacer_minimized(false);
                                ctx.was_suspended = false;
                                ctx.frame_dropped = true;
                                ctx.runtime.invalidate();
                                ctx.note_pending_pacer_immediate();
                            } else {
                                ctx.set_pacer_visible(false);
                                ctx.residency.set_visible(false);
                                ctx.was_suspended = true;
                            }
                        }
                        if !stay_visible {
                            self.coordinator.registry.set_visible(self.source_id, false);
                        }
                    }
                    WindowCommand::MinimizeAfterCleanPresent => {
                        if let Some(ctx) = self.coordinator.registry.get_mut(self.source_id) {
                            let currently_visible = ctx.residency.is_visible();
                            let now = Instant::now();
                            let _ = ctx.deferred_reveal.cancel();
                            if ctx.deferred_hide.request_minimize(currently_visible, now) {
                                ctx.set_pacer_visible(true);
                                ctx.set_pacer_occluded(false);
                                ctx.set_pacer_minimized(false);
                                ctx.was_suspended = false;
                                ctx.frame_dropped = true;
                                ctx.runtime.invalidate();
                                ctx.note_pending_pacer_immediate();
                            }
                        }
                    }
                    WindowCommand::HideAfterImmediateCloak => {
                        handled_close_or_hide = true;
                        let _ = self
                            .coordinator
                            .hide_target_window_after_immediate_cloak(self.source_id);
                    }
                    WindowCommand::HideTargetAfterImmediateCloak { target } => {
                        let _ = self
                            .coordinator
                            .hide_target_window_after_immediate_cloak(target);
                    }
                    WindowCommand::SetContentShieldPolicy(policy) => {
                        let _ = self
                            .coordinator
                            .set_target_content_shield_policy(self.source_id, policy);
                    }
                    WindowCommand::SetContentShieldActive {
                        active,
                        iconic_placeholder,
                    } => {
                        let _ = self.coordinator.set_target_content_shield_active(
                            self.source_id,
                            active,
                            iconic_placeholder,
                        );
                    }
                    WindowCommand::SetContentShieldIconicSpec(spec) => {
                        let _ = self
                            .coordinator
                            .set_target_content_shield_iconic_spec(self.source_id, spec);
                    }
                    WindowCommand::SetTargetContentShieldPolicy { target, policy } => {
                        let _ = self
                            .coordinator
                            .set_target_content_shield_policy(target, policy);
                    }
                    WindowCommand::SetTargetContentShieldActive {
                        target,
                        active,
                        iconic_placeholder,
                    } => {
                        let _ = self.coordinator.set_target_content_shield_active(
                            target,
                            active,
                            iconic_placeholder,
                        );
                    }
                    WindowCommand::SetOuterRect(rect) => {
                        let _ = self.coordinator.apply_headless_standard_outer_rect(
                            self.source_id,
                            rect,
                            true,
                            true,
                        );
                    }
                    WindowCommand::SetOuterPosition { x, y } => {
                        if self
                            .coordinator
                            .floating_host
                            .capabilities()
                            .supports_global_positioning
                        {
                            if let Some(cur) = self
                                .coordinator
                                .registry
                                .get(self.source_id)
                                .map(|ctx| ctx.outer_bounds())
                            {
                                let rect = ScreenRect::new(x, y, cur.width, cur.height);
                                let _ = self.coordinator.apply_headless_standard_outer_rect(
                                    self.source_id,
                                    rect,
                                    false,
                                    true,
                                );
                            }
                        }
                    }
                    WindowCommand::SetInnerSize { width, height } => {
                        if let Some(cur) = self
                            .coordinator
                            .registry
                            .get(self.source_id)
                            .map(|ctx| ctx.outer_bounds())
                        {
                            let rect = ScreenRect::new(cur.x, cur.y, width, height);
                            let _ = self.coordinator.apply_headless_standard_outer_rect(
                                self.source_id,
                                rect,
                                true,
                                true,
                            );
                        }
                    }
                    WindowCommand::SetMinSize(min_size) => {
                        let current =
                            if let Some(ctx) = self.coordinator.registry.get_mut(self.source_id) {
                                ctx.set_min_size(min_size);
                                (!ctx.runtime.is_maximized()).then(|| ctx.outer_bounds())
                            } else {
                                None
                            };
                        if let Some(rect) = current {
                            let _ = self.coordinator.apply_headless_standard_outer_rect(
                                self.source_id,
                                rect,
                                true,
                                true,
                            );
                        }
                    }
                    WindowCommand::SetMaxSize(max_size) => {
                        let current =
                            if let Some(ctx) = self.coordinator.registry.get_mut(self.source_id) {
                                ctx.set_max_size(max_size);
                                (!ctx.runtime.is_maximized()).then(|| ctx.outer_bounds())
                            } else {
                                None
                            };
                        if let Some(rect) = current {
                            let _ = self.coordinator.apply_headless_standard_outer_rect(
                                self.source_id,
                                rect,
                                true,
                                true,
                            );
                        }
                    }
                    WindowCommand::SetMaximized {
                        maximized,
                        normal_bounds,
                    } => {
                        if maximized {
                            let ref_rect = if let Some(ctx) =
                                self.coordinator.registry.get_mut(self.source_id)
                            {
                                let cur = ctx.outer_bounds();
                                if let Some(nb) = normal_bounds {
                                    ctx.set_normal_bounds(Some(nb));
                                } else if !ctx.runtime.is_maximized() {
                                    ctx.set_normal_bounds(Some(cur));
                                }
                                ctx.runtime.sync_window_maximized(true);
                                Some(normal_bounds.unwrap_or(cur))
                            } else {
                                None
                            };
                            if let Some(ref_rect) = ref_rect {
                                if !self.coordinator.headless_work_areas.is_empty() {
                                    let work_area = self
                                        .coordinator
                                        .select_work_area_for_rect(ref_rect)
                                        .work_area;
                                    let _ = self.coordinator.apply_headless_standard_outer_rect(
                                        self.source_id,
                                        work_area,
                                        false,
                                        false,
                                    );
                                }
                            }
                        } else {
                            let restore_target = if let Some(ctx) =
                                self.coordinator.registry.get_mut(self.source_id)
                            {
                                ctx.runtime.sync_window_maximized(false);
                                normal_bounds.or_else(|| ctx.normal_bounds())
                            } else {
                                None
                            };
                            if let Some(target_rect) = restore_target {
                                let _ = self.coordinator.apply_headless_standard_outer_rect(
                                    self.source_id,
                                    target_rect,
                                    true,
                                    true,
                                );
                            }
                        }
                    }
                    WindowCommand::StartDrag
                    | WindowCommand::Minimize
                    | WindowCommand::ToggleMaximize
                    | WindowCommand::ShowSystemMenu { .. }
                    | WindowCommand::BeginExternalFileDrag(_)
                    | WindowCommand::BeginExternalDrag(_)
                    | WindowCommand::SetImeCursorArea { .. }
                    | WindowCommand::SetWindowRegion(_)
                    | WindowCommand::SetTaskbarProgress { .. } => {}
                    WindowCommand::ActivateForeground => {
                        if let Some(ctx) = self.coordinator.registry.get_mut(self.source_id) {
                            let _ = ctx.deferred_hide.cancel();
                        }
                    }
                    WindowCommand::SyncDragProxyGhost {
                        title,
                        screen_rect,
                        visible,
                    } => {
                        self.coordinator.sync_drag_proxy_ghost_state(
                            self.source_id,
                            &title,
                            screen_rect,
                            visible,
                        );
                    }
                    WindowCommand::SyncDragProxyComposite {
                        title,
                        screen_rect,
                        visible,
                        content,
                    } => {
                        self.coordinator.sync_drag_proxy_composite_state(
                            self.source_id,
                            &title,
                            screen_rect,
                            visible,
                            content,
                        );
                    }
                    WindowCommand::CloseDragProxyGhost => {
                        self.coordinator.close_drag_proxy_ghost_window();
                    }
                    WindowCommand::SetTargetOuterPosition { target, x, y } => {
                        let _ = self
                            .coordinator
                            .set_target_window_outer_position(target, x, y);
                    }
                    WindowCommand::SetTargetVisible { target, visible } => {
                        let _ = self.coordinator.set_target_window_visible(target, visible);
                    }
                    WindowCommand::SetTargetVisualStealth { target, stealth } => {
                        let _ = self
                            .coordinator
                            .set_target_window_visual_stealth(target, stealth);
                    }
                    WindowCommand::SetTargetVisualOpacity { target, opacity } => {
                        let _ = self
                            .coordinator
                            .set_target_window_visual_opacity(target, opacity);
                    }
                    WindowCommand::SetTargetClickThrough {
                        target,
                        click_through,
                    } => {
                        let _ = self
                            .coordinator
                            .set_target_window_click_through(target, click_through);
                    }
                    WindowCommand::ActivateTargetWindow { target } => {
                        let _ = self.coordinator.activate_target_window(target);
                    }
                }
                crate::window_host_core::CommandStepOutcome {
                    exit: false,
                    handled_close_or_hide,
                    explicit_visible: None,
                    stop_draining: false,
                }
            }
        }

        let mut to_close = Vec::new();
        let mut exit_app = false;
        let dispatch_outcome = {
            let mut adapter = MultiWindowHeadlessCommandAdapter {
                coordinator: self,
                source_id,
                to_close: &mut to_close,
                exit_app: &mut exit_app,
            };
            crate::window_host_core::dispatch_window_commands(&mut adapter, allow_request_close)
        };
        if exit_app || self.pending_app_exit {
            to_close.extend(self.exit_app_headless());
            return (to_close, true);
        }
        for target in &to_close {
            if self.close_window(*target) {
                self.pending_window_close_requests.push(*target);
            }
        }
        if self.geometries_dirty {
            self.sync_all_window_geometries_to_runtimes();
        }
        (to_close, dispatch_outcome.handled_close_or_hide)
    }

    /// 在共享设备丢失或释放时，同步失效所有已注册窗口的 BC7 图集与降级缓存并标记重绘。
    fn invalidate_all_windows_bc7(&mut self) {
        for slot in self.registry.iter_mut() {
            slot.context.bc7_fallback_pages.clear();
            slot.context.bc7_fallback_standalone.clear();
            slot.context
                .runtime
                .asset_hub_mut()
                .invalidate_all_bc7_pages();
            slot.context
                .runtime
                .asset_hub_mut()
                .invalidate_all_tile_atlas();
            slot.context.runtime.invalidate();
        }
    }

    fn release_shared_gpu(&mut self) {
        self.invalidate_all_windows_bc7();
        if let Some(gpu) = self.shared_gpu.take() {
            gpu.wait_idle();
            if let Ok(owned) = Arc::try_unwrap(gpu) {
                owned.destroy();
            }
        }
    }

    /// 为指定窗口绑定（或设备重建后重绑）共享 Vulkan `Gpu`、`Surface`、`Swapchain` 与 `Renderer`。
    fn reattach_window_gpu_resources(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) -> Result<(), String> {
        if self.gpu_recovery_aborted {
            return Err(
                "shared GPU recovery was aborted by circuit breaker; refusing vkCreateDevice"
                    .to_string(),
            );
        }
        let id = platform_window_id(window);
        let size = window.inner_size();
        let (width, height) = (size.width.max(1), size.height.max(1));

        let gpu = if let Some(existing) = &self.shared_gpu {
            Arc::clone(existing)
        } else {
            let instance_extensions = window_instance_extensions(window)?;
            let gpu_config = conservative_recovery_gpu_config(
                instance_extensions,
                self.pipeline_cache_path.clone(),
            );
            log::warn!(
                "[unbound-app] Shared GPU recovery: old device released; creating conservative recovery GPU (timeout={}ms).",
                GPU_DEVICE_LOST_REBUILD_TIMEOUT.as_millis()
            );
            let gpu =
                match create_recovery_gpu_with_timeout(GPU_DEVICE_LOST_REBUILD_TIMEOUT, move || {
                    recover_with(conservative_recovery_policy(), || {
                        Gpu::new(gpu_config.clone())
                    })
                    .map(|(gpu, _attempts)| gpu)
                }) {
                    Ok(gpu) => gpu,
                    Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker {
                        summary,
                        detail,
                    }) => {
                        self.gpu_recovery_aborted = true;
                        return Err(format!("{summary} ({detail})"));
                    }
                    Err(SharedGpuRecoveryError::RecoverableFailed(err)) => {
                        return Err(err);
                    }
                };
            log::warn!(
                "[unbound-app] Shared GPU recovery: conservative recovery GPU created ({}); recreating surface and swapchain.",
                gpu.device_name()
            );
            record_gpu_runtime_metadata(gpu.device_name(), detect_rtss_vulkan_layer_loaded());
            let shared = Arc::new(gpu);
            self.shared_gpu = Some(Arc::clone(&shared));
            shared
        };

        let surface = window
            .create_vulkan_surface(&gpu)
            .map_err(|err| format!("surface creation failed: {}", err.diagnostic_report()))?;

        let Some(ctx) = self.registry.get_mut(id) else {
            surface.destroy(&gpu);
            return Err("window context missing during GPU reattach".to_string());
        };
        if gpu.is_software_rasterizer() {
            window.set_dwm_frame_extension_disabled(true);
            ctx.software_surface_committed = false;
        }
        let reattach_now = Instant::now();
        ctx.flush_pending_to_platform_pacer(&mut state.pacer, reattach_now);
        sync_window_context_refresh_rate(ctx, state, window, reattach_now);
        sync_window_context_frame_pacing(ctx, state, reattach_now);
        let os_scale = ctx.sync_os_scale(window);
        let composite_alpha = resolve_composite_alpha(ctx.surface_alpha, &surface, &gpu);
        ctx.runtime
            .set_premultiplied_surface(composite_alpha == CompositeAlphaMode::PreMultiplied);
        let sync_mode = state.pacer.pacing_config().present_sync_mode;
        let present = build_present_config(
            &gpu.enabled_device_extensions,
            sync_mode,
            composite_alpha,
            window.resize_anchor(),
        );
        let allow_win32_dcomp =
            crate::win32_dcomp_bridge::should_enable_win32_no_redirection_bitmap(
                &ctx.config,
                ctx.config.win32_no_redirection_bitmap,
            );
        let (swapchain, dcomp_controller) =
            match crate::win32_dcomp_bridge::create_swapchain_with_dcomp_hook(
                &gpu,
                &surface,
                window,
                width,
                height,
                &present,
                allow_win32_dcomp,
                ctx.dcomp_controller.clone(),
            ) {
                Ok(result) => result,
                Err(err) => {
                    surface.destroy(&gpu);
                    return Err(format!(
                        "swapchain creation failed: {}",
                        err.diagnostic_report()
                    ));
                }
            };
        let mut renderer = match Renderer::new_shared_with_format(
            Arc::clone(&gpu),
            width,
            height,
            Some(swapchain.format()),
        ) {
            Ok(r) => r,
            Err(err) => {
                swapchain.destroy(&gpu);
                surface.destroy(&gpu);
                return Err(format!(
                    "renderer creation failed: {}",
                    err.diagnostic_report()
                ));
            }
        };
        let atlases = match AtlasSet::new(&gpu, 64) {
            Ok(a) => Arc::new(a),
            Err(err) => {
                swapchain.destroy(&gpu);
                surface.destroy(&gpu);
                renderer.destroy();
                return Err(format!(
                    "atlas creation failed: {}",
                    err.diagnostic_report()
                ));
            }
        };
        if let Err(err) = renderer.install_atlases(Arc::clone(&atlases)) {
            swapchain.destroy(&gpu);
            surface.destroy(&gpu);
            renderer.destroy();
            return Err(format!("atlas install failed: {}", err.diagnostic_report()));
        }
        if let Ok(mut batch) = gpu.begin_startup_upload_batch() {
            atlases.record_init_first_pages(&gpu, &mut batch);
            let _ = batch.finish();
        }

        let (chain_w, chain_h) = swapchain.extent();
        ctx.committed_request = (width, height);
        ctx.swapchain_dirty = false;
        ctx.frame_dropped = true;
        ctx.theme_driver.invalidate_uploaded();
        ctx.runtime.sync_physical_viewport(
            Vec2::new(chain_w.max(1) as f32, chain_h.max(1) as f32),
            os_scale,
        );
        if self.video_zero_copy_demoted {
            renderer.demote_video_upload_to_async_staging();
        }
        let bc7_caps = renderer.compressed_texture_capabilities();
        ctx.runtime.asset_hub_mut().set_bc7_capabilities(bc7_caps);
        ctx.runtime.asset_hub_mut().set_bc7_gpu_backed(true);
        ctx.runtime.asset_hub_mut().set_tile_atlas_gpu_backed(true);
        ctx.runtime
            .asset_hub_mut()
            .set_gpu_device_luid(renderer.device_luid().map(|luid| luid.bytes));
        ctx.runtime
            .asset_hub_mut()
            .set_video_upload_tier(renderer.video_upload_capabilities().active_tier);
        let actual_mode = Some(swapchain.present_mode());
        state.pacer.set_actual_present_mode(actual_mode);
        let init_now = Instant::now();
        ctx.runtime
            .context_mut()
            .sync_frame_pacing_telemetry(state.pacer.telemetry(init_now));
        ctx.runtime
            .context_mut()
            .sync_frame_headroom(state.pacer.frame_headroom(init_now));
        ctx.swapchain = Some(swapchain);
        ctx.dcomp_controller = dcomp_controller;
        ctx.surface = Some(surface);
        ctx.renderer = Some(renderer);
        ctx.register_all_viewport_passes();
        state.set_present_extensions(&gpu.enabled_device_extensions);
        ctx.sync_appearance(window);
        window.request_redraw();
        Ok(())
    }

    /// 在共享 GPU 设备丢失恢复前全量清理所有框架侧 `Arc<Gpu>` 持有者并调用应用预清理钩子。
    ///
    /// 返回清理前后的 `Arc::strong_count(&shared_gpu)` 快照，供诊断日志与零叠建准入判定使用。
    pub(crate) fn cleanup_all_shared_gpu_holders(&mut self) -> (usize, usize) {
        let strong_before = self.shared_gpu.as_ref().map_or(0, Arc::strong_count);
        log::warn!(
            "[unbound-app] Shared GPU recovery cleanup starting (strong_count_before={strong_before})."
        );
        if let Some(gpu) = &self.shared_gpu {
            gpu.mark_device_lost();
        }

        self.devtools_window_to_target.clear();
        self.pending_devtools_creations.clear();
        for (host_id, mut surf) in self.devtools_windows.drain() {
            surf.wait_all_in_flight_and_unbind_preview();
            let dt_wid = surf.window_id();
            #[cfg(feature = "control-plane")]
            if let Some(ref gw) = self.control_gateway {
                gw.unbind_undocked_devtools_host(dt_wid.0);
            }
            surf.destroy();
            self.pending_window_close_requests.push(dt_wid);
            if let Some(host_ctx) = self.registry.get_mut(host_id) {
                host_ctx.runtime.reset_undocked_devtools_accessibility();
            }
        }

        if let Some(tray_surface) = self.tray_menu_surface.take() {
            tray_surface.destroy();
        }
        if let Some(prewarmed_win) = self.tray_menu_host.prewarmed_window_id() {
            self.pending_window_close_requests.push(prewarmed_win);
            let _ = self.tray_menu_host.unbind_prewarmed_window(prewarmed_win);
        } else {
            self.tray_menu_host.dismiss();
        }
        self.tray_menu_shown = false;
        self.tray_menu_last_rect = None;
        self.tray_menu_dirty = false;
        self.tray_menu_last_surface_ctx = None;

        self.active_drag_proxy_shared_snapshot = None;
        self.active_drag_proxy_source_snapshot = None;
        self.active_drag_composite = None;
        self.active_drag_proxy_content = None;

        for slot in self.registry.iter_mut() {
            let ctx = &mut slot.context;
            ctx.invalidate_gpu_state_for_device_lost();
            let renderer = ctx.renderer.take();
            let swapchain = ctx.swapchain.take();
            let surface = ctx.surface.take();
            if let Some(renderer) = renderer {
                // 设备已处于 DeviceLost 失活态，严禁调用 `wait_idle()` 触发驱动同步阻塞。
                renderer.gpu.mark_device_lost();
                if let Some(swapchain) = swapchain {
                    swapchain.destroy(&renderer.gpu);
                }
                if let Some(surface) = surface {
                    surface.destroy(&renderer.gpu);
                }
                renderer.destroy();
            } else if let Some(shared_gpu) = &self.shared_gpu {
                if let Some(swapchain) = swapchain {
                    swapchain.destroy(shared_gpu);
                }
                if let Some(surface) = surface {
                    surface.destroy(shared_gpu);
                }
            }
        }

        if let Some(hook) = self.on_before_gpu_recovery.as_mut() {
            hook();
        }

        let strong_after = self.shared_gpu.as_ref().map_or(0, Arc::strong_count);
        log::warn!(
            "[unbound-app] Shared GPU recovery cleanup finished (strong_count_before={strong_before}, strong_count_after={strong_after})."
        );
        (strong_before, strong_after)
    }

    /// 在检测到 `RTSSVkLayer64.dll` 注入且发生 `VK_ERROR_DEVICE_LOST` 时，放弃全部失活 Vulkan 句柄的显式销毁。
    ///
    /// 严禁调用 `vkDeviceWaitIdle`、`vkDestroySwapchainKHR`、`vkDestroySurfaceKHR` 或 `vkDestroyDevice`，
    /// 仅执行纯 CPU 侧状态失效、应用预清理钩子与句柄剥离，交由进程退出时由操作系统统一回收。
    pub(crate) fn abandon_all_shared_gpu_holders(&mut self) -> (usize, usize) {
        let strong_before = self.shared_gpu.as_ref().map_or(0, Arc::strong_count);
        log::warn!(
            "[unbound-app] Abandoning shared GPU holders without Vulkan destroy due to RTSS layer conflict (strong_count_before={strong_before})."
        );
        if let Some(gpu) = &self.shared_gpu {
            gpu.abandon_after_device_lost();
        }

        self.devtools_window_to_target.clear();
        self.pending_devtools_creations.clear();
        for (host_id, surf) in self.devtools_windows.drain() {
            let dt_wid = surf.window_id();
            #[cfg(feature = "control-plane")]
            if let Some(ref gw) = self.control_gateway {
                gw.unbind_undocked_devtools_host(dt_wid.0);
            }
            // 失活表面严禁调用 `vkDestroySurfaceKHR`，仅脱离托管并请求关窗。
            std::mem::forget(surf);
            self.pending_window_close_requests.push(dt_wid);
            if let Some(host_ctx) = self.registry.get_mut(host_id) {
                host_ctx.runtime.reset_undocked_devtools_accessibility();
            }
        }

        if let Some(tray_surface) = self.tray_menu_surface.take() {
            std::mem::forget(tray_surface);
        }
        if let Some(prewarmed_win) = self.tray_menu_host.prewarmed_window_id() {
            self.pending_window_close_requests.push(prewarmed_win);
            let _ = self.tray_menu_host.unbind_prewarmed_window(prewarmed_win);
        } else {
            self.tray_menu_host.dismiss();
        }
        self.tray_menu_shown = false;
        self.tray_menu_last_rect = None;
        self.tray_menu_dirty = false;
        self.tray_menu_last_surface_ctx = None;

        self.active_drag_proxy_shared_snapshot = None;
        self.active_drag_proxy_source_snapshot = None;
        self.active_drag_composite = None;
        self.active_drag_proxy_content = None;

        for slot in self.registry.iter_mut() {
            let ctx = &mut slot.context;
            ctx.invalidate_gpu_state_for_device_lost();
            // 剥离全部窗口级 Vulkan 句柄，避免后续 `WindowContext::drop` 触发 `destroy_vulkan`。
            if let Some(renderer) = ctx.renderer.take() {
                renderer.gpu.abandon_after_device_lost();
                std::mem::forget(renderer);
            }
            if let Some(swapchain) = ctx.swapchain.take() {
                std::mem::forget(swapchain);
            }
            let _ = ctx.surface.take();
        }

        if let Some(hook) = self.on_before_gpu_recovery.as_mut() {
            hook();
        }

        let strong_after = self.shared_gpu.as_ref().map_or(0, Arc::strong_count);
        log::warn!(
            "[unbound-app] Shared GPU abandonment finished (strong_count_before={strong_before}, strong_count_after={strong_after})."
        );
        (strong_before, strong_after)
    }

    /// 共享设备丢失时清理全部窗口与附加表面的失效 Vulkan 资源，通过准入熔断后以保守配置重建当前窗口设备，
    /// 其余窗口在下次重绘时惰性重绑（ADR-0069）。
    fn recover_shared_gpu(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        origin: DeviceLostOrigin,
    ) -> Result<(), SharedGpuRecoveryError> {
        let _heartbeat_guard =
            unbound_platform::MainLoopHeartbeat::global().enter_gpu_recovery_guard();
        log::error!(
            "[unbound-app] Initiating shared GPU recovery ({}).",
            origin.format_origin()
        );
        crate::crash::record_breadcrumb(
            origin.frame,
            "gpu_recovery",
            origin.breadcrumb_detail("multi_window_device_lost"),
        );

        // 无论是否存在活跃视频表面，共享设备恢复后一律强制降级视频零拷贝上传为异步 staging。
        self.video_zero_copy_demoted = true;

        // 必须在任何 Vulkan 销毁调用（`wait_idle`/`vkDestroySwapchainKHR`/`vkDestroySurfaceKHR`）之前
        // 探测 RTSS 隐式层：RTSS 注入态下销毁已丢失设备的 Surface/Swapchain 会经由 NVIDIA DXGI 桥
        // 在内核态 `NtGdiDdDDIDestroyAllocation2` 发生不可中断死锁，导致进程彻底无法被终止。
        let rtss_loaded = detect_rtss_vulkan_layer_loaded();
        let (_strong_before, _strong_after) = if rtss_loaded {
            let counts = self.abandon_all_shared_gpu_holders();
            log::error!(
                "[unbound-app] Detected {RTSS_VULKAN_LAYER_MODULE} during GPU recovery ({}, strong_count_before={}, strong_count_after={}); skipping Vulkan teardown and aborting vkCreateDevice.",
                origin.format_origin(),
                counts.0,
                counts.1,
            );
            crate::crash::record_breadcrumb(
                origin.frame,
                "gpu_recovery",
                origin.breadcrumb_detail("abort_rtss_layer_conflict"),
            );
            counts
        } else {
            self.cleanup_all_shared_gpu_holders()
        };

        let old_gpu = self.shared_gpu.take();
        let result = run_gpu_recovery_gate(
            old_gpu,
            rtss_loaded,
            |owned| {
                owned.destroy_after_device_lost();
            },
            || self.reattach_window_gpu_resources(state, window),
        );

        match result {
            Ok(()) => {
                for slot in self.registry.iter_mut() {
                    slot.context.runtime.on_snapshot_pool_device_recovered();
                }
                crate::crash::record_breadcrumb(
                    origin.frame,
                    "gpu_recovery",
                    origin.breadcrumb_detail("multi_window_recovered"),
                );
                Ok(())
            }
            Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker { summary, detail }) => {
                self.gpu_recovery_aborted = true;
                crate::crash::record_breadcrumb(
                    origin.frame,
                    "gpu_recovery",
                    origin.breadcrumb_detail("circuit_breaker_aborted"),
                );
                Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker {
                    summary,
                    detail: origin.fault_detail(&detail),
                })
            }
            Err(SharedGpuRecoveryError::RecoverableFailed(err)) => {
                if self.gpu_recovery_aborted {
                    crate::crash::record_breadcrumb(
                        origin.frame,
                        "gpu_recovery",
                        origin.breadcrumb_detail("circuit_breaker_aborted"),
                    );
                    Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker {
                        summary: err.clone(),
                        detail: origin.fault_detail(&err),
                    })
                } else {
                    Err(SharedGpuRecoveryError::RecoverableFailed(
                        origin.fault_detail(&err),
                    ))
                }
            }
        }
    }

    fn attach_window_gpu(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        config: WindowConfig,
        explicit_host_capabilities: Option<crate::host_capabilities::HostCapabilities>,
    ) {
        let id = platform_window_id(window);
        let host_capabilities =
            self.resolve_window_host_capabilities(id, &config, explicit_host_capabilities);
        let config = host_capabilities.apply_to_window_config(config);
        let app = self.factory.create(id, &config);
        let mut ctx =
            WindowContext::new_boxed_with_host_capabilities(app, &config, host_capabilities);
        ctx.app_icon = self.resolve_window_app_icon(host_capabilities);
        if self.configure_primary_splash_for_ctx(&mut ctx, config.role)
            && ctx.deferred_show_on_first_frame
        {
            // 延迟显窗期间保持首帧调度活跃，避免隐藏态被平台帧节流挂起而永远无法触发首帧显窗。
            let now = Instant::now();
            ctx.set_pacer_visible(true);
            state.pacer.set_visible(true);
            state.pacer.request_immediate(now);
            window.request_redraw();
        }
        if let Some(waker) = &self.waker {
            ctx.runtime
                .set_waker(Arc::new(SignalWaker(Arc::clone(waker))));
        }

        let os_scale = ctx.sync_os_scale(window);
        let size = window.inner_size();
        let (width, height) = (size.width.max(1), size.height.max(1));
        ctx.committed_request = (width, height);
        ctx.runtime
            .sync_physical_viewport(Vec2::new(width as f32, height as f32), os_scale);

        let gpu = if let Some(existing) = &self.shared_gpu {
            Arc::clone(existing)
        } else {
            let preloaded = self
                .preloaded_gpu_ready
                .take()
                .and_then(Result::ok)
                .or_else(|| {
                    self.preloaded_gpu
                        .take()
                        .and_then(|handle| handle.join().ok())
                        .and_then(Result::ok)
                });
            let created = if let Some(gpu) = preloaded {
                Ok(gpu)
            } else {
                let instance_extensions = match window_instance_extensions(window) {
                    Ok(extensions) => extensions,
                    Err(error) => {
                        eprintln!(
                            "[unbound-app] Window display handle initialization failed: {error}"
                        );
                        window.request_close();
                        return;
                    }
                };
                let gpu_config = GpuConfig {
                    app_name: "Unbound Multi-Window App".to_string(),
                    instance_extensions,
                    device_extensions: vec![
                        "VK_KHR_swapchain".to_string(),
                        "VK_EXT_swapchain_maintenance1".to_string(),
                        "VK_KHR_present_mode_fifo_latest_ready".to_string(),
                        "VK_EXT_present_mode_fifo_latest_ready".to_string(),
                        "VK_KHR_present_wait".to_string(),
                        "VK_KHR_dynamic_rendering".to_string(),
                        "VK_KHR_synchronization2".to_string(),
                    ],
                    pipeline_cache_path: self.pipeline_cache_path.clone(),
                    ..Default::default()
                };
                Gpu::new(gpu_config)
            };
            match created {
                Ok(gpu) => {
                    record_gpu_runtime_metadata(
                        gpu.device_name(),
                        detect_rtss_vulkan_layer_loaded(),
                    );
                    self.startup_trace
                        .set_pipeline_cache_hit(gpu.pipeline_cache_hit());
                    self.startup_trace
                        .mark(crate::startup_trace::StartupMilestone::GpuReady);
                    let shared = Arc::new(gpu);
                    self.shared_gpu = Some(Arc::clone(&shared));
                    shared
                }
                Err(error) => {
                    eprintln!(
                        "[unbound-app] Shared Vulkan device initialization failed:\n{}",
                        error.diagnostic_report()
                    );
                    window.request_close();
                    return;
                }
            }
        };

        let surface = match window.create_vulkan_surface(&gpu) {
            Ok(surface) => surface,
            Err(error) => {
                eprintln!(
                    "[unbound-app] Could not create Vulkan surface:\n{}",
                    error.diagnostic_report()
                );
                window.request_close();
                return;
            }
        };

        let is_software_rasterizer = gpu.is_software_rasterizer();
        if is_software_rasterizer {
            // 软光栅（如 Windows + Mesa Lavapipe）通过 GDI WSI 呈现，禁用一切非零 DWM 帧扩展并归零边距。
            window.set_dwm_frame_extension_disabled(true);
        }
        let attach_now = Instant::now();
        ctx.flush_pending_to_platform_pacer(&mut state.pacer, attach_now);
        sync_window_context_refresh_rate(&mut ctx, state, window, attach_now);
        sync_window_context_frame_pacing(&mut ctx, state, attach_now);
        let composite_alpha = resolve_composite_alpha(ctx.surface_alpha, &surface, &gpu);
        ctx.runtime
            .set_premultiplied_surface(composite_alpha == CompositeAlphaMode::PreMultiplied);
        let sync_mode = state.pacer.pacing_config().present_sync_mode;
        let present = build_present_config(
            &gpu.enabled_device_extensions,
            sync_mode,
            composite_alpha,
            window.resize_anchor(),
        );
        let allow_win32_dcomp =
            crate::win32_dcomp_bridge::should_enable_win32_no_redirection_bitmap(
                &ctx.config,
                ctx.config.win32_no_redirection_bitmap,
            );
        let (swapchain, dcomp_controller) =
            match crate::win32_dcomp_bridge::create_swapchain_with_dcomp_hook(
                &gpu,
                &surface,
                window,
                width,
                height,
                &present,
                allow_win32_dcomp,
                ctx.dcomp_controller.clone(),
            ) {
                Ok(result) => result,
                Err(error) => {
                    eprintln!(
                        "[unbound-app] Could not create swapchain ({width}x{height}):\n{}",
                        error.diagnostic_report()
                    );
                    surface.destroy(&gpu);
                    window.request_close();
                    return;
                }
            };

        let actual_mode = Some(swapchain.present_mode());
        state.pacer.set_actual_present_mode(actual_mode);
        let init_now = Instant::now();
        ctx.runtime
            .context_mut()
            .sync_frame_pacing_telemetry(state.pacer.telemetry(init_now));
        ctx.runtime
            .context_mut()
            .sync_frame_headroom(state.pacer.frame_headroom(init_now));
        let device_extensions = gpu.enabled_device_extensions.clone();
        let mut renderer = match Renderer::new_shared_with_format(
            Arc::clone(&gpu),
            width,
            height,
            Some(swapchain.format()),
        ) {
            Ok(renderer) => renderer,
            Err(error) => {
                eprintln!(
                    "[unbound-app] Could not create shared-device renderer ({width}x{height}):\n{}",
                    error.diagnostic_report()
                );
                swapchain.destroy(&gpu);
                surface.destroy(&gpu);
                window.request_close();
                return;
            }
        };
        let _ = renderer.set_lightweight_timing_enabled(true);
        state
            .pacer
            .set_gpu_timestamp_supported(renderer.timestamp_query_supported());

        // 每个窗口拥有独立的 AppRuntime（独立的 GlyphCache 与 AssetHub），因此必须分配
        // 独立的 AtlasSet，避免多窗口各自从 (layer=0, x=0, y=0) 分配时互相覆盖字形槽位。
        let atlases = match AtlasSet::new(&gpu, 64) {
            Ok(a) => Arc::new(a),
            Err(error) => {
                eprintln!(
                    "[unbound-app] Could not create window atlas set:\n{}",
                    error.diagnostic_report()
                );
                swapchain.destroy(&gpu);
                surface.destroy(&gpu);
                renderer.destroy();
                window.request_close();
                return;
            }
        };

        if let Err(error) = renderer.install_atlases(Arc::clone(&atlases)) {
            eprintln!(
                "[unbound-app] Could not install window atlases:\n{}",
                error.diagnostic_report()
            );
            swapchain.destroy(&gpu);
            surface.destroy(&gpu);
            renderer.destroy();
            window.request_close();
            return;
        }
        if let Ok(mut batch) = gpu.begin_startup_upload_batch() {
            atlases.record_init_first_pages(&gpu, &mut batch);
            let _ = batch.finish();
        }

        let (chain_w, chain_h) = swapchain.extent();
        ctx.runtime.sync_physical_viewport(
            Vec2::new(chain_w.max(1) as f32, chain_h.max(1) as f32),
            os_scale,
        );
        let bc7_caps = renderer.compressed_texture_capabilities();
        ctx.runtime.asset_hub_mut().set_bc7_capabilities(bc7_caps);
        ctx.runtime.asset_hub_mut().set_bc7_gpu_backed(true);
        ctx.runtime.asset_hub_mut().set_tile_atlas_gpu_backed(true);
        ctx.runtime
            .asset_hub_mut()
            .set_gpu_device_luid(renderer.device_luid().map(|luid| luid.bytes));
        ctx.swapchain = Some(swapchain);
        ctx.dcomp_controller = dcomp_controller;
        if self.video_zero_copy_demoted {
            renderer.demote_video_upload_to_async_staging();
        }
        let video_tier = renderer.video_upload_capabilities().active_tier;
        ctx.runtime
            .asset_hub_mut()
            .set_video_upload_tier(video_tier);
        ctx.surface = Some(surface);
        ctx.renderer = Some(renderer);
        ctx.register_all_viewport_passes();
        let metrics = Arc::new(FrameHitMetrics::new());
        metrics.set_scale_factor(os_scale);
        if let Some(material) = resolve_initial_backdrop_extension(
            ctx.runtime.backdrop(),
            config.backdrop,
            ctx.runtime.premultiplied_surface(),
            is_software_rasterizer,
        ) {
            // 安装子类化前预先同步初始后景扩展标记，避免 DwmExtendFrameIntoClientArea 先被覆写回 (0,0,1,0) 再抖动刷回 (-1,-1,-1,-1)。
            metrics
                .backdrop_extended
                .store(true, std::sync::atomic::Ordering::Release);
            metrics.backdrop_material_raw.store(
                material.dwm_backdrop_type_raw(),
                std::sync::atomic::Ordering::Release,
            );
        }
        window.install_custom_frame(metrics.clone());
        ctx.frame_metrics = Some(metrics);

        state.set_present_extensions(&device_extensions);
        let client_screen = window.client_rect_on_screen();
        let (outer_x, outer_y) = window
            .outer_position()
            .unwrap_or((client_screen.x, client_screen.y));
        let outer_rect = ScreenRect::new(
            outer_x,
            outer_y,
            client_screen.width.max(width).max(1),
            client_screen.height.max(height).max(1),
        );
        ctx.screen_origin = (client_screen.x, client_screen.y);
        ctx.set_outer_bounds(outer_rect);
        ctx.runtime
            .set_window_screen_origin((client_screen.x, client_screen.y), id);
        let now_secs = self.theme_clock_epoch.elapsed().as_secs_f64();
        let trigger_secs = {
            let app_ctx = ctx.runtime.context();
            let sys_accent = app_ctx.resolved_system_accent();
            let sys_bits =
                sys_accent.map(|c| [c.r.to_bits(), c.g.to_bits(), c.b.to_bits(), c.a.to_bits()]);
            let key = (app_ctx.theme, app_ctx.preset, app_ctx.accent, sys_bits);
            match self.shared_theme_trigger {
                Some((prev_key, ts)) if prev_key == key => ts,
                _ => {
                    self.shared_theme_trigger = Some((key, now_secs));
                    now_secs
                }
            }
        };
        let _ = ctx.sync_theme_at(window, now_secs, trigger_secs);
        ctx.sync_appearance(window);
        ctx.last_frame = Instant::now();
        let (native_hwnd, monitor_id) = crate::extract_platform_window_handles(window);
        ctx.native_hwnd = native_hwnd;
        ctx.runtime.set_native_hwnd(native_hwnd);
        ctx.runtime.set_monitor_id(monitor_id);
        let work_areas = if !self.headless_work_areas.is_empty() {
            self.headless_work_areas.clone()
        } else {
            unbound_platform::all_monitors()
        };
        ctx.runtime.set_monitor_work_areas(Arc::new(work_areas));

        let caps = window.capabilities();
        self.floating_host.set_capabilities(caps);
        let role = config.role;
        let policy = config.floating_policy;
        let visible = config.visible;
        let _ = self
            .registry
            .insert_with_hwnd(id, ctx, window.native_hwnd());
        self.registry.set_visible(id, visible);
        if role != WindowRole::Standard {
            let state = self
                .floating_host
                .register(id, role, policy, outer_rect, visible);
            let eff = state.effective_policy;
            let mut initial_visible = visible;
            let mut initial_rect = outer_rect;
            if self
                .floating_host
                .drag_proxy()
                .is_some_and(|proxy| matches_pending_drag_proxy(&config, proxy))
                && self.floating_host.bind_drag_proxy_window(id)
            {
                if let Some(proxy) = self.floating_host.drag_proxy().cloned() {
                    initial_visible = proxy.visible;
                    initial_rect = proxy.outer_rect;
                    self.registry.set_visible(id, initial_visible);
                    if let Some(bound_ctx) = self.registry.get_mut(id) {
                        bound_ctx.config.title = proxy.title.clone();
                        bound_ctx.config.ghost_purpose = Some(proxy.purpose);
                        bound_ctx.config.floating_policy.ghost_purpose = Some(proxy.purpose);
                        bound_ctx.set_screen_origin((initial_rect.x, initial_rect.y));
                        bound_ctx.set_outer_bounds(initial_rect);
                    }
                    if proxy.purpose == GhostPurpose::DragProxy {
                        self.push_drag_proxy_content_to_window(id);
                    }
                }
            }
            window.set_always_on_top(eff.always_on_top);
            window.set_click_through(eff.click_through);
            if self
                .floating_host
                .capabilities()
                .supports_global_positioning
            {
                window.set_outer_rect(initial_rect);
            }
            window.set_visible_no_activate(initial_visible);
            if let Some(slot) = self.registry.get_mut(id) {
                slot.runtime.sync_window_always_on_top(eff.always_on_top);
            }
            if !eff.no_activate && initial_visible && self.focused_window_id.is_none() {
                self.focused_window_id = Some(id);
            }
        } else {
            let eff_topmost = policy.always_on_top && caps.supports_topmost;
            if eff_topmost {
                window.set_always_on_top(true);
            }
            if let Some(slot) = self.registry.get_mut(id) {
                slot.runtime.sync_window_always_on_top(eff_topmost);
            }
            if !policy.no_activate && visible {
                self.record_window_activated(id);
                if self.focused_window_id.is_none() {
                    self.focused_window_id = Some(id);
                }
            }
        }
        self.geometries_dirty = true;
        self.sync_all_window_geometries_to_runtimes();
        if let Some(hook) = self.on_window_created.as_mut() {
            hook(id, window);
        }
    }

    fn drain_window_commands_live(
        &mut self,
        id: WindowId,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) -> Flow {
        self.drain_window_commands_live_with_outcome(id, state, window)
            .0
    }

    fn drain_window_commands_live_with_outcome(
        &mut self,
        id: WindowId,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) -> (Flow, Option<bool>) {
        let (flow, explicit_visible, _) =
            self.drain_window_commands_live_inner(id, state, window, true);
        (flow, explicit_visible)
    }

    /// 原生窗口命令排空内部实现：支持 `allow_request_close` 防同帧重入护栏，并返回
    /// `(flow, explicit_visible, handled_close_or_hide)` 供 `ExitOnLastWindow` 兜底闭环判定。
    fn drain_window_commands_live_inner(
        &mut self,
        id: WindowId,
        state: &mut PlatformState,
        window: &NativeWindow,
        allow_request_close: bool,
    ) -> (Flow, Option<bool>, bool) {
        let mut outbound_drag = None;
        let mut close_targets = Vec::new();
        let mut close_self = false;

        let mut deferred_visible = false;
        let mut deferred_floating = Vec::new();
        let mut deferred_cross_drag = Vec::new();
        let pooled_ghost_hwnd = self
            .floating_host
            .drag_proxy()
            .filter(|p| p.purpose == GhostPurpose::DragProxy)
            .and_then(|p| p.window_id)
            .or_else(|| self.floating_host.pooled_drag_proxy_window_id())
            .and_then(|ghost_id| self.registry.get(ghost_id))
            .and_then(|ghost_ctx| ghost_ctx.native_hwnd);
        let mut outbound_drag_outcome = None;
        let mut exit_app = false;

        struct MultiWindowLiveCommandAdapter<'a, A: Application> {
            coordinator: &'a mut MultiWindowCoordinator<A>,
            id: WindowId,
            state: &'a mut PlatformState,
            window: &'a NativeWindow,
            outbound_drag: &'a mut Option<OutboundDragRequest>,
            close_targets: &'a mut Vec<WindowId>,
            close_self: &'a mut bool,
            deferred_visible: &'a mut bool,
            deferred_floating: &'a mut Vec<WindowCommand>,
            deferred_cross_drag: &'a mut Vec<WindowCommand>,
            exit_app: &'a mut bool,
        }

        impl<A: Application> crate::window_host_core::WindowCommandHost
            for MultiWindowLiveCommandAdapter<'_, A>
        {
            fn drain_commands(&mut self) -> Vec<WindowCommand> {
                self.coordinator
                    .registry
                    .get_mut(self.id)
                    .map(|ctx| ctx.runtime.drain_window_commands())
                    .unwrap_or_default()
            }

            fn request_close_mode(&self) -> crate::window_host_core::RequestCloseDispatchMode {
                crate::window_host_core::RequestCloseDispatchMode::Deferred
            }

            fn begin_request_close(&mut self) -> crate::window_host_core::RequestCloseActionResult {
                let visible_count = self.coordinator.visible_window_count();
                let has_live_tray = self.coordinator.has_live_tray();
                let policy_and_action = self.coordinator.registry.get_mut(self.id).map(|ctx| {
                    let policy = ctx.runtime.window_close_policy();
                    let action =
                        ctx.residency
                            .handle_close_request(policy, visible_count, has_live_tray);
                    if action == crate::CloseAction::HideToTray {
                        let _ = ctx.deferred_reveal.cancel();
                        let _ = ctx.deferred_hide.cancel();
                        self.window.set_visible(false);
                        self.state.pacer.set_visible(false);
                        ctx.sync_mirror_from_platform_pacer(&self.state.pacer);
                        ctx.was_suspended = true;
                    }
                    (policy, action)
                });
                let Some((policy, action)) = policy_and_action else {
                    return crate::window_host_core::RequestCloseActionResult::Skipped;
                };
                match action {
                    crate::CloseAction::HideToTray => {
                        self.coordinator.registry.set_visible(self.id, false);
                        crate::window_host_core::RequestCloseActionResult::HiddenToTray {
                            explicit_visible: Some(false),
                        }
                    }
                    crate::CloseAction::Exit => {
                        *self.close_self = true;
                        crate::window_host_core::RequestCloseActionResult::Exit { exit_now: false }
                    }
                    crate::CloseAction::DispatchToApp => {
                        let stopped =
                            self.coordinator
                                .registry
                                .get_mut(self.id)
                                .is_some_and(|ctx| {
                                    let outcome = ctx.runtime.request_close_outcome();
                                    self.state.pacer.note_activity(Instant::now());
                                    outcome.propagation == crate::Propagation::Stop
                                });
                        crate::window_host_core::RequestCloseActionResult::Dispatched {
                            policy,
                            stopped,
                        }
                    }
                }
            }

            fn drain_nested_commands(&mut self) -> crate::window_host_core::CommandDispatchOutcome {
                let (nested_flow, nested_visible, nested_handled_close_or_hide) = self
                    .coordinator
                    .drain_window_commands_live_inner(self.id, self.state, self.window, false);
                crate::window_host_core::CommandDispatchOutcome {
                    should_exit: nested_flow == Flow::Exit,
                    explicit_visible: nested_visible,
                    handled_close_or_hide: nested_handled_close_or_hide,
                    deferred_request_close: false,
                }
            }

            fn should_fallback_close(
                &self,
                policy: crate::WindowClosePolicy,
                stopped: bool,
                nested_handled_close_or_hide: bool,
            ) -> bool {
                policy != crate::WindowClosePolicy::Custom
                    && !stopped
                    && !nested_handled_close_or_hide
                    && self.coordinator.registry.get(self.id).is_some()
            }

            fn apply_fallback_close(&mut self) -> bool {
                *self.close_self = true;
                false
            }

            fn dispatch_command(
                &mut self,
                cmd: WindowCommand,
            ) -> crate::window_host_core::CommandStepOutcome {
                let id = self.id;
                let state = &mut *self.state;
                let window = self.window;
                let mut explicit_visible = None;
                let mut handled_close_or_hide = false;
                if let Some(ctx) = self.coordinator.registry.get_mut(id) {
                    match cmd {
                        WindowCommand::StartDrag => {
                            let _ = window.drag_window();
                        }
                        WindowCommand::Minimize => {
                            window.set_minimized(true);
                        }
                        WindowCommand::ToggleMaximize => {
                            window.set_maximized(!window.is_maximized());
                        }
                        WindowCommand::RequestClose => {}
                        WindowCommand::Close => {
                            *self.close_self = true;
                            handled_close_or_hide = true;
                        }
                        WindowCommand::ExitApp => {
                            *self.exit_app = true;
                            handled_close_or_hide = true;
                            return crate::window_host_core::CommandStepOutcome {
                                exit: false,
                                handled_close_or_hide,
                                explicit_visible,
                                stop_draining: true,
                            };
                        }
                        WindowCommand::ShowSystemMenu { pos } => {
                            let os_scale = (window.scale_factor() as f32).max(0.5);
                            let ui_scale =
                                (ctx.runtime.context().effective_scale() / os_scale).max(0.5);
                            let os_logical_pos = pos.map(|(x, y)| (x * ui_scale, y * ui_scale));
                            window.show_system_menu(os_logical_pos);
                        }
                        WindowCommand::SetThrottlePolicy(policy) => {
                            state.pacer.set_throttle_policy(policy);
                            ctx.sync_mirror_from_platform_pacer(&state.pacer);
                        }
                        WindowCommand::BeginExternalFileDrag(request) => {
                            *self.outbound_drag = Some(OutboundDragRequest {
                                payload: PlatformDragPayload::from_files(request.paths),
                                allow_copy: request.allow_copy,
                                allow_move: request.allow_move,
                                allow_link: request.allow_link,
                                excluded_hwnds: Vec::new(),
                            });
                        }
                        WindowCommand::BeginExternalDrag(request) => {
                            *self.outbound_drag = Some(request);
                        }
                        WindowCommand::SyncNativePopup {
                            id: popup_id,
                            config,
                        } => {
                            if ctx.popup_host.sync_popup(popup_id, config).is_some() {
                                self.coordinator
                                    .pending_popup_syncs
                                    .push((popup_id, config));
                            }
                        }
                        WindowCommand::CloseNativePopup { id: popup_id } => {
                            if ctx.popup_host.close_popup(popup_id).is_some() {
                                self.coordinator.pending_popup_closes.push(popup_id);
                            }
                        }
                        WindowCommand::OpenWindow(mut config) => {
                            let _ = ensure_launch_token(&mut config);
                            self.coordinator
                                .pending_windows
                                .push_back(PendingWindowRequest::plain(config));
                        }
                        WindowCommand::OpenFloatingWindow { config, placement } => {
                            self.deferred_floating
                                .push(WindowCommand::OpenFloatingWindow { config, placement });
                        }
                        WindowCommand::OpenFloatingWindowWithTag {
                            config,
                            placement,
                            tag,
                        } => {
                            self.deferred_floating
                                .push(WindowCommand::OpenFloatingWindowWithTag {
                                    config,
                                    placement,
                                    tag,
                                });
                        }
                        WindowCommand::CloseWindow(target)
                        | WindowCommand::CloseFloatingWindow(target) => {
                            handled_close_or_hide = true;
                            if target == id {
                                *self.close_self = true;
                            } else {
                                self.close_targets.push(target);
                            }
                        }
                        WindowCommand::SetImeCursorArea {
                            x,
                            y,
                            width,
                            height,
                        } => {
                            window.set_ime_cursor_area(
                                unbound_platform::PhysicalPosition::new(x, y),
                                unbound_platform::PhysicalSize::new(width, height),
                            );
                            ctx.ime_cursor_sync.record_explicit((x, y, width, height));
                            ctx.explicit_ime_area_set = true;
                        }
                        WindowCommand::SetVisible(visible) => {
                            if !visible {
                                handled_close_or_hide = true;
                            }
                            explicit_visible = Some(visible);
                            if visible {
                                let _ = ctx.deferred_hide.cancel();
                                if ctx.arm_deferred_reveal(state, window, false) {
                                    *self.deferred_visible = true;
                                } else {
                                    window.set_visible(true);
                                    state.pacer.set_visible(true);
                                    ctx.sync_mirror_from_platform_pacer(&state.pacer);
                                    ctx.residency.set_visible(true);
                                    ctx.was_suspended = false;
                                    ctx.frame_dropped = true;
                                    ctx.runtime.invalidate();
                                    let now = Instant::now();
                                    state.pacer.request_immediate(now);
                                    window.request_redraw();
                                    *self.deferred_visible = false;
                                }
                            } else {
                                let _ = ctx.deferred_reveal.cancel();
                                let _ = ctx.deferred_hide.cancel();
                                if ctx.content_shield.is_active() {
                                    ctx.content_shield.on_immediate_cloak_hide();
                                    window.set_dwm_cloaked(true);
                                    window.set_needs_clean_present_before_uncloak(true);
                                }
                                window.set_visible(false);
                                state.pacer.set_visible(false);
                                ctx.sync_mirror_from_platform_pacer(&state.pacer);
                                ctx.residency.set_visible(false);
                                ctx.was_suspended = true;
                                *self.deferred_visible = false;
                            }
                        }
                        WindowCommand::HideAfterCleanPresent => {
                            handled_close_or_hide = true;
                            explicit_visible = Some(false);
                            if ctx.arm_deferred_hide(state, window) {
                                *self.deferred_visible = true;
                            } else {
                                window.set_visible(false);
                                state.pacer.set_visible(false);
                                ctx.sync_mirror_from_platform_pacer(&state.pacer);
                                ctx.residency.set_visible(false);
                                ctx.was_suspended = true;
                                *self.deferred_visible = false;
                            }
                        }
                        WindowCommand::MinimizeAfterCleanPresent => {
                            if !ctx.arm_deferred_minimize(state, window) {
                                ctx.apply_deferred_minimize_completion(state, window);
                            }
                        }
                        WindowCommand::HideAfterImmediateCloak => {
                            handled_close_or_hide = true;
                            explicit_visible = Some(false);
                            *self.deferred_visible = false;
                            ctx.apply_immediate_cloak_hide(state, window);
                        }
                        WindowCommand::SetContentShieldPolicy(policy) => {
                            ctx.content_shield.set_policy(policy);
                            window.set_content_shield_policy(policy);
                        }
                        WindowCommand::SetContentShieldActive {
                            active,
                            iconic_placeholder,
                        } => {
                            let _ = ctx.apply_content_shield_active(
                                active,
                                iconic_placeholder,
                                state,
                                window,
                            );
                        }
                        WindowCommand::SetContentShieldIconicSpec(spec) => {
                            ctx.content_shield.set_iconic_spec(spec);
                            window.set_iconic_placeholder_spec(spec);
                        }
                        WindowCommand::ActivateForeground => {
                            let _ = ctx.deferred_hide.cancel();
                            if !ctx.deferred_reveal.note_activate_foreground() {
                                window.activate_foreground();
                            }
                        }
                        WindowCommand::SetOuterPosition { x, y } => {
                            window.set_outer_position(x, y);
                        }
                        WindowCommand::SetInnerSize { width, height } => {
                            window.set_inner_size(width, height);
                        }
                        WindowCommand::SetOuterRect(rect) => {
                            window.set_outer_rect(rect);
                        }
                        WindowCommand::SetMinSize(min_size) => {
                            ctx.set_min_size(min_size);
                            window.set_min_size(min_size);
                        }
                        WindowCommand::SetMaxSize(max_size) => {
                            ctx.set_max_size(max_size);
                            window.set_max_size(max_size);
                        }
                        WindowCommand::SetMaximized {
                            maximized,
                            normal_bounds,
                        } => {
                            window.set_maximized_with_bounds(maximized, normal_bounds);
                        }
                        WindowCommand::SetAlwaysOnTop(topmost) => {
                            self.deferred_floating
                                .push(WindowCommand::SetWindowAlwaysOnTop { id, topmost });
                        }
                        WindowCommand::SetWindowRegion(region) => {
                            window.set_window_region(region.as_ref());
                        }
                        WindowCommand::SetFullscreen(fullscreen) => {
                            let prev_accepts = ctx.runtime.runtime_accepts_dock_drop();
                            window.set_fullscreen(fullscreen);
                            ctx.runtime.sync_window_fullscreen(window.is_fullscreen());
                            if ctx.runtime.runtime_accepts_dock_drop() != prev_accepts {
                                self.coordinator.geometries_dirty = true;
                            }
                        }
                        WindowCommand::SetTaskbarProgress {
                            completed,
                            total,
                            state: progress_state,
                        } => {
                            if let Some(raw_window_handle::RawWindowHandle::Win32(handle)) =
                                unbound_platform::backend::raw_window_handle(window)
                            {
                                unbound_platform::set_taskbar_progress(
                                    handle.hwnd.get(),
                                    completed,
                                    total,
                                    progress_state,
                                );
                            }
                        }
                        other @ (WindowCommand::UpdateFloatingPolicy { .. }
                        | WindowCommand::SetWindowVisibleNoActivate { .. }
                        | WindowCommand::SetWindowAlwaysOnTop { .. }
                        | WindowCommand::SetWindowClickThrough { .. }
                        | WindowCommand::SetWindowOuterRect { .. }
                        | WindowCommand::SnapFloatingWindow { .. }
                        | WindowCommand::SetWindowFullscreen { .. }) => {
                            self.deferred_floating.push(other);
                        }
                        other @ (WindowCommand::SyncDragProxyGhost { .. }
                        | WindowCommand::SyncDragProxyComposite { .. }
                        | WindowCommand::CloseDragProxyGhost
                        | WindowCommand::SetTargetOuterPosition { .. }
                        | WindowCommand::SetTargetVisible { .. }
                        | WindowCommand::SetTargetVisualStealth { .. }
                        | WindowCommand::SetTargetVisualOpacity { .. }
                        | WindowCommand::SetTargetClickThrough { .. }
                        | WindowCommand::ActivateTargetWindow { .. }
                        | WindowCommand::HideTargetAfterImmediateCloak { .. }
                        | WindowCommand::SetTargetContentShieldPolicy { .. }
                        | WindowCommand::SetTargetContentShieldActive { .. }) => {
                            self.deferred_cross_drag.push(other);
                        }
                    }
                }
                crate::window_host_core::CommandStepOutcome {
                    exit: false,
                    handled_close_or_hide,
                    explicit_visible,
                    stop_draining: false,
                }
            }
        }

        let mut dispatch_outcome = {
            let mut adapter = MultiWindowLiveCommandAdapter {
                coordinator: self,
                id,
                state,
                window,
                outbound_drag: &mut outbound_drag,
                close_targets: &mut close_targets,
                close_self: &mut close_self,
                deferred_visible: &mut deferred_visible,
                deferred_floating: &mut deferred_floating,
                deferred_cross_drag: &mut deferred_cross_drag,
                exit_app: &mut exit_app,
            };
            crate::window_host_core::dispatch_window_commands(&mut adapter, allow_request_close)
        };
        let mut explicit_visible = dispatch_outcome.explicit_visible;
        let mut handled_close_or_hide = dispatch_outcome.handled_close_or_hide;
        if let Some(ctx) = self.registry.get_mut(id) {
            if let Some(ref request) = outbound_drag {
                let mut driver = OutboundDragModalDriver::default();
                if let Some(hwnd) = pooled_ghost_hwnd {
                    driver = driver.with_ghost_hwnd(hwnd, (14, 18));
                }
                let outcome = run_outbound_drag_realtime(
                    ctx,
                    &mut state.pacer,
                    request,
                    driver,
                    || window.request_redraw(),
                    begin_outbound_drag_with_driver,
                );
                outbound_drag_outcome = Some(outcome);
            }
            let desired_cursor = crate::cursor_icon_from_kind(ctx.runtime.cursor());
            if window.current_cursor() != desired_cursor {
                window.set_cursor(desired_cursor);
            }
        }

        if exit_app || self.pending_app_exit {
            return (self.prepare_app_exit_live(), explicit_visible, true);
        }

        if let Some(outcome) = outbound_drag_outcome {
            // Atomically clean up cross-window drag & hide the pooled drag proxy on exit/cancel
            // so moving back into the source window never freezes or leaves double-shadows.
            let _ = outcome;
            self.close_drag_proxy_ghost_window();
            self.active_drag_hud = None;
            self.active_drag_composite = None;
        }

        if !deferred_floating.is_empty() {
            self.floating_host.set_capabilities(window.capabilities());
            let live_work_area = window.work_area();
            for cmd in std::mem::take(&mut deferred_floating) {
                match cmd {
                    WindowCommand::OpenFloatingWindow { config, placement } => {
                        let resolved = if let Some(area) = &live_work_area {
                            let mut c = config;
                            c.decorations = false;
                            c.surface_alpha = SurfaceAlpha::PreMultiplied;
                            if let Some(strategy) = placement {
                                let rect = resolve_floating_placement(&strategy, area.work_area);
                                let scale =
                                    if area.scale_factor.is_finite() && area.scale_factor > 0.0 {
                                        area.scale_factor
                                    } else {
                                        1.0
                                    };
                                c.position = WindowPosition::Physical {
                                    x: rect.x,
                                    y: rect.y,
                                };
                                c.width =
                                    (f64::from(rect.width.max(1)) / scale).round().max(1.0) as u32;
                                c.height =
                                    (f64::from(rect.height.max(1)) / scale).round().max(1.0) as u32;
                            }
                            c
                        } else {
                            self.resolve_open_floating_config(config, placement)
                        };
                        let mut resolved = resolved;
                        let _ = ensure_launch_token(&mut resolved);
                        self.pending_windows
                            .push_back(PendingWindowRequest::floating(resolved, id, 0));
                    }
                    WindowCommand::OpenFloatingWindowWithTag {
                        config,
                        placement,
                        tag,
                    } => {
                        let resolved = if let Some(area) = &live_work_area {
                            let mut c = config;
                            c.decorations = false;
                            c.surface_alpha = SurfaceAlpha::PreMultiplied;
                            if let Some(strategy) = placement {
                                let rect = resolve_floating_placement(&strategy, area.work_area);
                                let scale =
                                    if area.scale_factor.is_finite() && area.scale_factor > 0.0 {
                                        area.scale_factor
                                    } else {
                                        1.0
                                    };
                                c.position = WindowPosition::Physical {
                                    x: rect.x,
                                    y: rect.y,
                                };
                                c.width =
                                    (f64::from(rect.width.max(1)) / scale).round().max(1.0) as u32;
                                c.height =
                                    (f64::from(rect.height.max(1)) / scale).round().max(1.0) as u32;
                            }
                            c
                        } else {
                            self.resolve_open_floating_config(config, placement)
                        };
                        let mut resolved = resolved;
                        let _ = ensure_launch_token(&mut resolved);
                        self.pending_windows
                            .push_back(PendingWindowRequest::floating(resolved, id, tag));
                    }
                    WindowCommand::SnapFloatingWindow {
                        id: target,
                        desired,
                        snap_threshold,
                    } => {
                        let work_area = live_work_area
                            .as_ref()
                            .map(|m| m.work_area)
                            .unwrap_or_else(|| self.select_work_area_for_rect(desired).work_area);
                        let snap = solve_edge_snap(desired, work_area, snap_threshold);
                        if self
                            .floating_host
                            .set_snap_anchor(target, snap.rect, Some(snap.anchor))
                            && self
                                .floating_host
                                .capabilities()
                                .supports_global_positioning
                        {
                            let sync = self.pending_floating_live_syncs.entry(target).or_default();
                            sync.outer_rect = Some(snap.rect);
                        }
                    }
                    other => self.apply_floating_command_state(&other),
                }
            }
        }

        for cmd in std::mem::take(&mut deferred_cross_drag) {
            match cmd {
                WindowCommand::SyncDragProxyGhost {
                    title,
                    screen_rect,
                    visible,
                } => {
                    self.sync_drag_proxy_ghost_state(id, &title, screen_rect, visible);
                }
                WindowCommand::SyncDragProxyComposite {
                    title,
                    screen_rect,
                    visible,
                    content,
                } => {
                    self.sync_drag_proxy_composite_state(id, &title, screen_rect, visible, content);
                }
                WindowCommand::CloseDragProxyGhost => {
                    self.close_drag_proxy_ghost_window();
                }
                WindowCommand::SetTargetOuterPosition { target, x, y } => {
                    let _ = self.set_target_window_outer_position(target, x, y);
                }
                WindowCommand::SetTargetVisible { target, visible } => {
                    let _ = self.set_target_window_visible(target, visible);
                }
                WindowCommand::SetTargetVisualStealth { target, stealth } => {
                    let _ = self.set_target_window_visual_stealth(target, stealth);
                }
                WindowCommand::SetTargetVisualOpacity { target, opacity } => {
                    let _ = self.set_target_window_visual_opacity(target, opacity);
                }
                WindowCommand::SetTargetClickThrough {
                    target,
                    click_through,
                } => {
                    let _ = self.set_target_window_click_through(target, click_through);
                }
                WindowCommand::ActivateTargetWindow { target } => {
                    let _ = self.activate_target_window(target);
                }
                WindowCommand::HideTargetAfterImmediateCloak { target } => {
                    let _ = self.hide_target_window_after_immediate_cloak(target);
                }
                WindowCommand::SetTargetContentShieldPolicy { target, policy } => {
                    let _ = self.set_target_content_shield_policy(target, policy);
                }
                WindowCommand::SetTargetContentShieldActive {
                    target,
                    active,
                    iconic_placeholder,
                } => {
                    let _ =
                        self.set_target_content_shield_active(target, active, iconic_placeholder);
                }
                _ => {}
            }
        }

        if let Some(visible) = explicit_visible.filter(|_| !deferred_visible) {
            self.registry.set_visible(id, visible);
        }

        self.flush_shield_live_sync(id, state, window);
        self.flush_floating_live_sync(id, window);

        if dispatch_outcome.deferred_request_close && !close_self {
            let mut adapter = MultiWindowLiveCommandAdapter {
                coordinator: self,
                id,
                state,
                window,
                outbound_drag: &mut outbound_drag,
                close_targets: &mut close_targets,
                close_self: &mut close_self,
                deferred_visible: &mut deferred_visible,
                deferred_floating: &mut deferred_floating,
                deferred_cross_drag: &mut deferred_cross_drag,
                exit_app: &mut exit_app,
            };
            let _ = crate::window_host_core::run_request_close(&mut adapter, &mut dispatch_outcome);
            explicit_visible = dispatch_outcome.explicit_visible;
            handled_close_or_hide = dispatch_outcome.handled_close_or_hide;
            if dispatch_outcome.should_exit {
                return (Flow::Exit, explicit_visible, true);
            }
        }

        for target in close_targets {
            if self.close_window(target) {
                self.pending_window_close_requests.push(target);
            }
        }

        if close_self {
            window.request_close();
            if self.close_window(id) {
                self.pending_window_close_requests.push(id);
            }
            if self.registry.is_empty() {
                return (Flow::Exit, explicit_visible, true);
            }
        }
        (Flow::Continue, explicit_visible, handled_close_or_hide)
    }

    /// 返回多窗口协调器中是否存在支持自定义菜单的存活托盘实例。
    fn has_custom_menu_capable_tray(&self) -> bool {
        self.registry.iter().any(|slot| {
            slot.context.runtime.has_live_tray() && slot.context.runtime.supports_custom_menu()
        })
    }

    /// 若自绘托盘菜单当前处于打开态且归属指定窗口，且主程序主题或表面材质上下文发生变化，则同步主题并触发重绘。
    fn sync_open_tray_menu_appearance(&mut self, owner_id: WindowId, theme_changed: bool) {
        if !self.tray_menu_host.is_open() || self.tray_menu_owner != Some(owner_id) {
            return;
        }
        let Some(ctx) = self.registry.get_mut(owner_id) else {
            return;
        };
        let driver_updated = ctx.sync_theme_driver_without_renderer();
        let surface_ctx = ctx.runtime.context().surface_context();
        if crate::tray_menu_host::sync_open_tray_menu_appearance_state(
            &mut self.tray_menu_host,
            self.tray_menu_last_surface_ctx,
            surface_ctx,
            theme_changed || driver_updated,
        ) {
            self.tray_menu_dirty = true;
            if let Some(win_id) = self.tray_menu_host.prewarmed_window_id() {
                self.pending_floating_live_syncs
                    .entry(win_id)
                    .or_default()
                    .request_redraw = true;
            }
        }
    }

    /// 隐藏预热托盘菜单窗并同步平台可见性与帧节拍器，确保事件循环彻底回归 0 FPS 休眠。
    fn hide_tray_menu_window(&mut self, state: &mut PlatformState, window: &NativeWindow) {
        window.set_visible(false);
        state.visible = false;
        state.pacer.set_visible(false);
        self.tray_menu_shown = false;
        self.tray_menu_last_rect = None;
        self.tray_menu_last_surface_ctx = None;
        self.tray_menu_dirty = false;
    }

    /// 在预热托盘菜单原生窗的独立交换链上渲染当前活动自绘菜单帧，返回是否处于深色主题。
    fn render_active_tray_menu_surface(&mut self) -> Result<bool, String> {
        let Some(popup_rect) = self.tray_menu_host.active_popup_rect() else {
            return Ok(false);
        };
        let Some(owner_id) = self.tray_menu_owner else {
            return Err("tray menu owner window unavailable".to_owned());
        };
        let Some(ctx) = self.registry.get_mut(owner_id) else {
            return Err("tray menu owner context unavailable".to_owned());
        };
        let Some(surface) = self.tray_menu_surface.as_mut() else {
            return Err("tray menu surface unavailable".to_owned());
        };
        let _ = ctx.sync_theme_driver_without_renderer();
        let surface_ctx = ctx.runtime.context().surface_context();
        let text_engine = ctx.runtime.text_engine_mut();
        let (glyph_cache, icon_atlas, clock) = surface.caches_and_clock_mut();
        let Some(frame) = self.tray_menu_host.build_render_frame(
            surface_ctx,
            text_engine,
            glyph_cache,
            icon_atlas,
            clock,
        ) else {
            return Ok(false);
        };
        let (theme_lut, is_dark) = ctx.theme_driver.lut_for_tray_theme(frame.theme);
        surface.render_frame(&frame, &theme_lut, popup_rect)?;
        self.tray_menu_last_surface_ctx = Some(surface_ctx);
        Ok(is_dark)
    }

    /// 排空指定窗口托管托盘的自定义上下文菜单请求并按认领协议同步预热窗或 0ms 退票回退原生。
    fn drain_custom_tray_menu_requests_live(&mut self, id: WindowId) {
        let requests = {
            let Some(ctx) = self.registry.get(id) else {
                return;
            };
            ctx.runtime.drain_custom_menu_requests()
        };
        if requests.is_empty() {
            return;
        }
        let prewarmed_win = self.tray_menu_host.prewarmed_window_id();
        for request in requests {
            let scale_factor = request.anchor.scale_factor;
            let result = {
                let Some(ctx) = self.registry.get_mut(id) else {
                    break;
                };
                let _ = ctx.sync_theme_driver_without_renderer();
                let host_rc = ctx.runtime.tray_host_handle();
                let host = host_rc.borrow();
                let surface_ctx = ctx.runtime.context().surface_context();
                let text_engine = ctx.runtime.text_engine_mut();
                let theme_driver = &ctx.theme_driver;
                let tray_menu_surface = &mut self.tray_menu_surface;
                // 首帧渲染前移至 `prepare_surface`（`claim_custom_menu` 之前）：
                // 任一交换链/字形/绘制错误立即触发 `reject_custom_menu` 实现 0ms 原生回退。
                self.tray_menu_host.present_request(
                    &host,
                    request,
                    |popup_rect, menu_desc, theme| {
                        let Some(surface) = tray_menu_surface.as_mut() else {
                            return Err("prewarmed tray menu surface not ready".to_owned());
                        };
                        let initial_state = ContextMenuState::new();
                        let (glyph_cache, icon_atlas, clock) = surface.caches_and_clock_mut();
                        let frame = TrayCustomMenuHost::build_render_frame_for(
                            menu_desc,
                            &initial_state,
                            theme,
                            surface_ctx,
                            scale_factor,
                            text_engine,
                            glyph_cache,
                            icon_atlas,
                            clock,
                        );
                        let (theme_lut, _) = theme_driver.lut_for_tray_theme(theme);
                        surface.render_frame(&frame, &theme_lut, popup_rect)
                    },
                )
            };
            if let TrayCustomMenuPresentResult::PresentedCustom { popup_rect } = result {
                self.tray_menu_owner = Some(id);
                self.tray_menu_dirty = true;
                self.tray_menu_shown = false;
                self.tray_menu_last_rect = None;
                if let Some(win_id) = prewarmed_win {
                    // 先在隐藏态调整外框并唤醒重绘，待 `frame()` 以精确尺寸完成渲染后再显式显示与激活，杜绝首帧拉伸闪烁。
                    self.pending_floating_live_syncs.insert(
                        win_id,
                        FloatingLiveSync {
                            visible: None,
                            topmost: Some(true),
                            click_through: Some(false),
                            visual_stealth: None,
                            visual_alpha: None,
                            outer_rect: Some(popup_rect),
                            fullscreen: None,
                            request_redraw: true,
                        },
                    );
                }
            }
        }
    }

    /// 在帧跳过、最小化、零尺寸或渲染/呈现失败时立即兜底显窗，防止窗口永久停留在隐藏态。
    fn flush_deferred_reveal_fallback(
        &mut self,
        id: WindowId,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) {
        let action = self
            .registry
            .get_mut(id)
            .and_then(|ctx| ctx.finish_deferred_reveal_on_window(state, window, true));
        if let Some(action) = action {
            self.registry.set_visible(id, true);
            if action.activate_foreground && !self.is_window_no_activate(id) {
                self.focused_window_id = Some(id);
            }
            self.geometries_dirty = true;
        }
    }

    /// 在帧跳过、最小化、零尺寸或渲染/呈现失败时立即兜底完成净帧隐藏或最小化，防止窗口卡在挂起态。
    fn flush_deferred_hide_fallback(
        &mut self,
        id: WindowId,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) -> bool {
        let completed = self.registry.get_mut(id).map(|ctx| {
            let done = ctx.finish_deferred_hide_on_window(state, window, true);
            (done, !ctx.residency.is_visible())
        });
        if let Some((true, became_hidden)) = completed {
            if became_hidden {
                self.registry.set_visible(id, false);
            }
            if self.focused_window_id == Some(id) {
                self.focused_window_id = None;
            }
            self.geometries_dirty = true;
            return true;
        }
        false
    }

    /// 轮询指定窗口的净帧隐藏/最小化极短超时；超时后立即完成兜底退出动作并同步注册表状态。
    fn poll_deferred_hide_timeout(
        &mut self,
        id: WindowId,
        now: Instant,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) -> bool {
        let completed = self.registry.get_mut(id).map(|ctx| {
            let done = ctx.poll_deferred_hide_timeout_on_window(now, state, window);
            (done, !ctx.residency.is_visible())
        });
        if let Some((true, became_hidden)) = completed {
            if became_hidden {
                self.registry.set_visible(id, false);
            }
            if self.focused_window_id == Some(id) {
                self.focused_window_id = None;
            }
            self.geometries_dirty = true;
            return true;
        }
        false
    }

    /// 排空指定窗口托管托盘事件、上报心跳，并同步 `HideToTray` 唤醒恢复与无托盘防僵尸退出。
    fn drain_tray_and_sync_residency(
        &mut self,
        id: WindowId,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) -> (bool, Flow) {
        self.drain_custom_tray_menu_requests_live(id);
        let (tray_dirty, tray_events) = {
            let Some(ctx) = self.registry.get_mut(id) else {
                return (false, Flow::Continue);
            };
            let (dirty, events) = ctx.runtime.drain_tray_events_with_list();
            ctx.runtime.report_tray_heartbeats();
            (dirty != crate::DirtyFlags::NONE, events)
        };
        let saw_activated = tray_events
            .iter()
            .any(|ev| matches!(ev, unbound_platform::TrayEvent::Activated { .. }));

        let (flow, explicit_visible) = if tray_dirty || !tray_events.is_empty() {
            self.drain_window_commands_live_with_outcome(id, state, window)
        } else {
            (Flow::Continue, None)
        };
        if flow == Flow::Exit {
            return (tray_dirty, Flow::Exit);
        }

        if saw_activated && explicit_visible != Some(false) {
            if let Some(ctx) = self.registry.get_mut(id) {
                if ctx.deferred_hide.cancel() {
                    // 等待净帧隐藏期间收到托盘激活：取消挂起隐藏并直接将当前可见窗口置顶前台。
                    window.activate_foreground();
                    let now = Instant::now();
                    state.pacer.request_immediate(now);
                    window.request_redraw();
                } else {
                    let policy = ctx.runtime.window_close_policy();
                    if !ctx.deferred_reveal.is_pending()
                        && ctx.residency.should_restore_on_tray_activate(policy)
                    {
                        // 先保持不可见直到新帧完成 present，避免托盘唤醒先闪现隐藏前的旧帧。
                        ctx.residency.set_visible(false);
                        let _ = ctx.arm_deferred_reveal(state, window, true);
                    }
                }
            }
        }

        if self.should_exit_windowless_now() {
            return (tray_dirty, self.prepare_app_exit_live());
        }

        (tray_dirty, Flow::Continue)
    }

    /// 识别平台窗口是否为原生弹出窗，返回 `(popup_id, owner_window_id)`。
    fn resolve_popup_window(&self, window: &NativeWindow) -> Option<(u64, WindowId)> {
        let win_id = platform_window_id(window);
        if let Some(&mapped) = self.native_popup_owners.get(&win_id) {
            return Some(mapped);
        }
        if let Some(popup_id) = window.popup_id() {
            for slot in self.registry.iter() {
                if slot.context.popup_host.get(popup_id).is_some() {
                    return Some((popup_id, slot.id));
                }
            }
            if let Some(primary) = self.registry.primary() {
                return Some((popup_id, primary));
            }
        }
        for slot in self.registry.iter() {
            if let Some(entry) = slot.context.popup_host.get_by_window(win_id) {
                return Some((entry.id, slot.id));
            }
        }
        None
    }
}

impl<A: Application> Drop for MultiWindowCoordinator<A> {
    fn drop(&mut self) {
        self.invoke_all_on_app_exit();
        self.devtools_window_to_target.clear();
        for (_, mut surf) in self.devtools_windows.drain() {
            surf.wait_all_in_flight_and_unbind_preview();
            #[cfg(feature = "control-plane")]
            if let Some(ref gw) = self.control_gateway {
                gw.unbind_undocked_devtools_host(surf.window_id().0);
            }
            surf.destroy();
        }
        if let Some(tray_surface) = self.tray_menu_surface.take() {
            tray_surface.destroy();
        }
        self.tray_menu_host.dismiss();
        let ids: Vec<WindowId> = self.registry.iter().map(|slot| slot.id).collect();
        for id in ids {
            let _ = self.close_window(id);
        }
        self.release_shared_gpu();
    }
}

/// 多窗帧循环中最初捕获到 `VK_ERROR_DEVICE_LOST` 的渲染阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeviceLostStage {
    /// 帧初等待上一在飞帧围栏。
    WaitForPreviousFrame,
    /// 非托管外部纹理操作。
    ExternalTextureOps,
    /// 托管外部纹理操作。
    ManagedExternalTextureOps,
    /// 视频表面上传与生命周期操作。
    VideoSurfaceOps,
    /// 自定义 3D 视口同步。
    SyncCustomViewports,
    /// 字形/图标图集批量上传。
    AtlasUploads,
    /// 交换链图像获取。
    Acquire,
    /// 主渲染提交。
    Render,
    /// 交换链呈现。
    Present,
}

impl DeviceLostStage {
    /// 返回稳定的蛇形阶段名称（用于面包屑、日志与故障报告）。
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::WaitForPreviousFrame => "wait_for_previous_frame",
            Self::ExternalTextureOps => "external_texture_ops",
            Self::ManagedExternalTextureOps => "managed_external_texture_ops",
            Self::VideoSurfaceOps => "video_surface_ops",
            Self::SyncCustomViewports => "sync_custom_viewports",
            Self::AtlasUploads => "atlas_uploads",
            Self::Acquire => "acquire",
            Self::Render => "render",
            Self::Present => "present",
        }
    }
}

/// 捕获到 `VK_ERROR_DEVICE_LOST` 时的结构化触发源上下文。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DeviceLostOrigin {
    /// 最初捕获设备丢失的渲染阶段。
    pub(crate) stage: DeviceLostStage,
    /// 触发窗口标识。
    pub(crate) window_id: WindowId,
    /// 触发窗口当前帧计数。
    pub(crate) frame: u64,
}

impl DeviceLostOrigin {
    /// 格式化触发阶段、窗口标识与帧号摘要。
    #[must_use]
    pub(crate) fn format_origin(self) -> String {
        format!(
            "stage={} window={:?} frame={}",
            self.stage.as_str(),
            self.window_id,
            self.frame
        )
    }

    /// 构造写入 `gpu_recovery` 面包屑的详情文本。
    #[must_use]
    pub(crate) fn breadcrumb_detail(self, event: &str) -> String {
        format!("{event} ({})", self.format_origin())
    }

    /// 将触发源上下文拼接至运行期故障报告 `detail` 字段。
    #[must_use]
    pub(crate) fn fault_detail(self, base_detail: &str) -> String {
        format!("{base_detail} | origin: {}", self.format_origin())
    }
}

/// 在 GPU 初始化或重建后写入运行期元数据，并在检测到 RTSS Vulkan 隐式层时输出启动告警。
pub(crate) fn record_gpu_runtime_metadata(
    adapter_name: impl Into<String>,
    rtss_layer_loaded: bool,
) {
    let adapter = adapter_name.into();
    if rtss_layer_loaded {
        let optional_present_extensions_stripped = last_init_diagnostics()
            .is_some_and(|diag| diag.rtss_optional_present_extensions_stripped);
        log::warn!(
            "[unbound-app] Detected RivaTuner Statistics Server (RTSS) Vulkan layer ({RTSS_VULKAN_LAYER_MODULE}) during GPU initialization (adapter={adapter}, optional_present_extensions_stripped={optional_present_extensions_stripped}); hot recovery after VK_ERROR_DEVICE_LOST is disabled to prevent driver deadlock. Add this application to the RTSS exclusion list (Application Detection Level = None)."
        );
    }
    crate::crash::set_runtime_metadata(crate::crash::build_gpu_runtime_metadata(
        "Vulkan",
        adapter,
        rtss_layer_loaded,
    ));
}

/// 构造命中 RTSS 隐式层冲突硬熔断时的故障摘要与技术细节（含排除列表操作指引）。
#[must_use]
pub(crate) fn rtss_recovery_abort_messages(
    remaining_strong_count: Option<usize>,
) -> (String, String) {
    let summary = format!(
        "Unrecoverable GPU device lost: RivaTuner Statistics Server (RTSS) overlay ({RTSS_VULKAN_LAYER_MODULE}) prevents hot Vulkan recovery; refusing vkCreateDevice. Add this application to the RTSS exclusion list (Application Detection Level = None)."
    );
    let strong_ctx = remaining_strong_count
        .map(|count| format!(" (strong_count={count})"))
        .unwrap_or_default();
    let detail = format!(
        "Detected RivaTuner Statistics Server (RTSS) Vulkan layer {RTSS_VULKAN_LAYER_MODULE} during VK_ERROR_DEVICE_LOST recovery{strong_ctx}; aborting rebuild to prevent driver deadlock. Add this application to the RTSS exclusion list (Application Detection Level = None) to enable hot GPU recovery."
    );
    (summary, detail)
}

/// 共享 GPU 设备丢失后的恢复准入决策。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GpuRecoveryAdmission {
    /// 未检测到冲突隐式层且旧设备无外部强引用残留，允许执行单次保守重建。
    AllowConservativeRebuild,
    /// 检测到 `RTSSVkLayer64.dll` 注入，严禁调用 `vkCreateDevice`，立即安全熔断。
    AbortRtssLayerConflict,
    /// 清理全部已知持有者后共享 `Arc<Gpu>` 仍残留外部强引用，严禁叠建新设备，立即安全熔断。
    AbortResidualStrongRefs {
        /// 清理后仍残留的 `Arc::strong_count`（必然 `> 1`）。
        remaining_strong_count: usize,
    },
}

/// 共享 GPU 恢复失败的分类错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SharedGpuRecoveryError {
    /// 命中零叠建或 RTSS 冲突硬熔断，必须立即终止恢复流程并上报不可恢复故障。
    UnrecoverableCircuitBreaker { summary: String, detail: String },
    /// 合法重建阶段发生错误，交由外层熔断器按连续失败计数处理。
    RecoverableFailed(String),
}

/// 基于 RTSS 隐式层探测状态与清理后的 `Arc::strong_count`，判定是否允许调用 `vkCreateDevice`。
#[must_use]
pub(crate) const fn evaluate_gpu_recovery_admission(
    rtss_layer_loaded: bool,
    remaining_strong_count: usize,
) -> GpuRecoveryAdmission {
    if rtss_layer_loaded {
        return GpuRecoveryAdmission::AbortRtssLayerConflict;
    }
    if remaining_strong_count > 1 {
        return GpuRecoveryAdmission::AbortResidualStrongRefs {
            remaining_strong_count,
        };
    }
    GpuRecoveryAdmission::AllowConservativeRebuild
}

/// 返回非 RTSS 场景保守单次重建使用的重试策略（`max_attempts = 1`）。
#[must_use]
pub(crate) const fn conservative_recovery_policy() -> RecoveryPolicy {
    RecoveryPolicy {
        max_attempts: 1,
        backoff_ms: 0,
    }
}

/// 构造设备丢失保守恢复用的 [`GpuConfig`]，显式剥离全部 4 项非必需呈现扩展并跳过磁盘管线缓存。
///
/// TDR 后的保守重建阶段不再读取磁盘管线缓存，避免陈旧或损坏缓存拖慢甚至卡死驱动重建流程。
#[must_use]
pub(crate) fn conservative_recovery_gpu_config(
    instance_extensions: Vec<String>,
    _pipeline_cache_path: Option<std::path::PathBuf>,
) -> GpuConfig {
    GpuConfig {
        app_name: "Unbound App (Recovered)".to_string(),
        instance_extensions,
        device_extensions: vec![
            "VK_KHR_swapchain".to_string(),
            "VK_EXT_swapchain_maintenance1".to_string(),
            "VK_KHR_present_mode_fifo_latest_ready".to_string(),
            "VK_EXT_present_mode_fifo_latest_ready".to_string(),
            "VK_KHR_present_wait".to_string(),
            "VK_KHR_dynamic_rendering".to_string(),
            "VK_KHR_synchronization2".to_string(),
        ],
        pipeline_cache_path: None,
        ..Default::default()
    }
    .without_optional_present_extensions()
}

/// 非 RTSS `DeviceLost` 路径下后台销毁旧 `VkDevice` 的超时门控上限。
pub(crate) const GPU_DEVICE_LOST_DESTROY_TIMEOUT: std::time::Duration =
    std::time::Duration::from_secs(2);

/// 非 RTSS `DeviceLost` 路径下后台重建新 `VkDevice` 的超时门控上限。
///
/// 防止 TDR 后驱动（如 NVIDIA `nvoglv64.dll`）在 `vkCreateDevice` 内部永久阻塞主线程并触发看门狗强杀。
pub(crate) const GPU_DEVICE_LOST_REBUILD_TIMEOUT: std::time::Duration =
    std::time::Duration::from_secs(5);

/// 在独立后台线程内以有界超时执行保守 GPU 重建；超时或线程异常退出时立即返回不可恢复熔断错误。
pub(crate) fn create_recovery_gpu_with_timeout<T, E, F>(
    timeout: std::time::Duration,
    create_gpu: F,
) -> Result<T, SharedGpuRecoveryError>
where
    T: Send + 'static,
    E: core::fmt::Debug + Send + 'static,
    F: FnOnce() -> Result<T, E> + Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<T, E>>(1);
    let spawn_result = std::thread::Builder::new()
        .name("unbound-gpu-rebuild".to_string())
        .spawn(move || {
            let result = create_gpu();
            let _ = tx.send(result);
        });
    match spawn_result {
        Ok(_detached_handle) => match rx.recv_timeout(timeout) {
            Ok(Ok(gpu)) => Ok(gpu),
            Ok(Err(err)) => Err(SharedGpuRecoveryError::RecoverableFailed(format!(
                "shared GPU creation failed: {err:?}"
            ))),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let timeout_ms = timeout.as_millis();
                log::error!(
                    "[unbound-app] Background recovery GPU creation timed out after {timeout_ms}ms; detaching hung thread and tripping circuit breaker."
                );
                Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker {
                    summary: format!(
                        "Unrecoverable GPU device lost: creating recovery GPU device timed out after {timeout_ms}ms."
                    ),
                    detail: format!(
                        "Background GPU rebuild thread did not finish within {timeout_ms}ms after DeviceLost; detached hung thread and tripped circuit breaker."
                    ),
                })
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                log::error!(
                    "[unbound-app] Background recovery GPU creation thread terminated unexpectedly; tripping circuit breaker."
                );
                Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker {
                    summary: "Unrecoverable GPU device lost: background GPU rebuild thread terminated unexpectedly.".to_string(),
                    detail: "Background GPU rebuild channel disconnected before completion; tripped circuit breaker.".to_string(),
                })
            }
        },
        Err(err) => {
            log::error!(
                "[unbound-app] Failed to spawn background recovery GPU creation thread: {err}; tripping circuit breaker."
            );
            Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker {
                summary:
                    "Unrecoverable GPU device lost: failed to spawn background GPU rebuild thread."
                        .to_string(),
                detail: format!(
                    "Failed to spawn background GPU rebuild thread ({err}); tripped circuit breaker."
                ),
            })
        }
    }
}

/// 执行共享 GPU 恢复准入与旧设备唯一释放门控（默认 `2.0s` 后台销毁超时）。
///
/// 硬不变量：
/// - 若 `rtss_layer_loaded` 为 `true`，`rebuild` 调用次数严格为 `0`；
/// - 若清理后 `Arc::try_unwrap(shared_gpu)` 失败（`strong_count > 1`），`rebuild` 调用次数严格为 `0`；
/// - 非 RTSS 场景下将 `destroy_old` 下沉至独立后台线程并通过 `2.0s` 超时门控：
///   - 超时内返回确认旧 `VkDevice` 释放完成，才放行单次保守 `rebuild`；
///   - 超时挂死或后台线程异常退出时，主线程立即脱离阻塞并触发 `UnrecoverableCircuitBreaker`，
///     `rebuild` 调用次数严格为 `0`（严守零叠建红线）。
pub(crate) fn run_gpu_recovery_gate<G, T, D, R>(
    shared_gpu: Option<Arc<G>>,
    rtss_layer_loaded: bool,
    destroy_old: D,
    rebuild: R,
) -> Result<T, SharedGpuRecoveryError>
where
    G: Send + 'static,
    D: FnOnce(G) + Send + 'static,
    R: FnMut() -> Result<T, String>,
{
    run_gpu_recovery_gate_with_timeout(
        shared_gpu,
        rtss_layer_loaded,
        GPU_DEVICE_LOST_DESTROY_TIMEOUT,
        destroy_old,
        rebuild,
    )
}

/// 带可配置后台销毁超时的 GPU 恢复准入门控（供单测注入短超时验证）。
pub(crate) fn run_gpu_recovery_gate_with_timeout<G, T, D, R>(
    shared_gpu: Option<Arc<G>>,
    rtss_layer_loaded: bool,
    destroy_timeout: std::time::Duration,
    destroy_old: D,
    mut rebuild: R,
) -> Result<T, SharedGpuRecoveryError>
where
    G: Send + 'static,
    D: FnOnce(G) + Send + 'static,
    R: FnMut() -> Result<T, String>,
{
    let remaining_strong_count = shared_gpu.as_ref().map_or(0, Arc::strong_count);
    match evaluate_gpu_recovery_admission(rtss_layer_loaded, remaining_strong_count) {
        GpuRecoveryAdmission::AbortRtssLayerConflict => {
            // RTSS 注入态下严禁调用 `destroy_old`（`vkDeviceWaitIdle`/`vkDestroyDevice`），
            // 防止驱动层在内核态不可中断死锁；调用方已通过 `abandon_after_device_lost` 屏蔽 `Drop`。
            drop(shared_gpu);
            let (summary, detail) = rtss_recovery_abort_messages(Some(remaining_strong_count));
            return Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker { summary, detail });
        }
        GpuRecoveryAdmission::AbortResidualStrongRefs {
            remaining_strong_count,
        } => {
            drop(shared_gpu);
            return Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker {
                summary: format!(
                    "Unrecoverable GPU device lost: shared GPU still has {remaining_strong_count} strong references after cleanup."
                ),
                detail: format!(
                    "Arc::try_unwrap(shared_gpu) failed with strong_count={remaining_strong_count}; refusing vkCreateDevice to prevent concurrent VkDevice deadlock."
                ),
            });
        }
        GpuRecoveryAdmission::AllowConservativeRebuild => {}
    }

    if let Some(gpu) = shared_gpu {
        match Arc::try_unwrap(gpu) {
            Ok(owned) => {
                let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
                let spawn_result = std::thread::Builder::new()
                    .name("unbound-gpu-destroy".to_string())
                    .spawn(move || {
                        destroy_old(owned);
                        let _ = tx.send(());
                    });
                match spawn_result {
                    Ok(_detached_handle) => match rx.recv_timeout(destroy_timeout) {
                        Ok(()) => {}
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            let timeout_ms = destroy_timeout.as_millis();
                            log::error!(
                                "[unbound-app] Background lost GPU device destroy timed out after {timeout_ms}ms; detaching hung thread and tripping circuit breaker without rebuild."
                            );
                            return Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker {
                                summary: format!(
                                    "Unrecoverable GPU device lost: destroying lost GPU device timed out after {timeout_ms}ms."
                                ),
                                detail: format!(
                                    "Background GPU destroy thread did not finish within {timeout_ms}ms; detached hung thread and refused vkCreateDevice to prevent overlapping VkDevice deadlock."
                                ),
                            });
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                            log::error!(
                                "[unbound-app] Background lost GPU device destroy thread terminated unexpectedly; tripping circuit breaker without rebuild."
                            );
                            return Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker {
                                summary: "Unrecoverable GPU device lost: background GPU destroy thread terminated unexpectedly.".to_string(),
                                detail: "Background GPU destroy channel disconnected before completion; refusing vkCreateDevice to prevent overlapping VkDevice deadlock.".to_string(),
                            });
                        }
                    },
                    Err(err) => {
                        log::error!(
                            "[unbound-app] Failed to spawn background GPU destroy thread: {err}; tripping circuit breaker without rebuild."
                        );
                        return Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker {
                            summary: "Unrecoverable GPU device lost: failed to spawn background destroy thread.".to_string(),
                            detail: format!(
                                "Failed to spawn background GPU destroy thread ({err}); refusing vkCreateDevice to prevent overlapping VkDevice deadlock."
                            ),
                        });
                    }
                }
            }
            Err(still_shared) => {
                let remaining = Arc::strong_count(&still_shared);
                drop(still_shared);
                return Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker {
                    summary: format!(
                        "Unrecoverable GPU device lost: shared GPU still has {remaining} strong references after cleanup."
                    ),
                    detail: format!(
                        "Arc::try_unwrap(shared_gpu) failed with strong_count={remaining}; refusing vkCreateDevice to prevent concurrent VkDevice deadlock."
                    ),
                });
            }
        }
    }

    rebuild().map_err(SharedGpuRecoveryError::RecoverableFailed)
}

/// 探测并同步单个窗口所在显示器刷新率至平台单一真相源 `state.pacer` 与遥测快照。
fn sync_window_context_refresh_rate<A: Application>(
    ctx: &mut WindowContext<A>,
    state: &mut PlatformState,
    window: &NativeWindow,
    now: Instant,
) {
    let hz = unbound_platform::resolve_display_refresh_hz(window.refresh_rate_hz());
    state.pacer.set_display_refresh_hz(hz);
    ctx.runtime
        .context_mut()
        .sync_frame_pacing_telemetry(state.pacer.telemetry(now));
    ctx.runtime
        .context_mut()
        .sync_frame_headroom(state.pacer.frame_headroom(now));
}

/// 排空窗口上下文中应用排队的帧率配置变更与主动交互声明，并直接同步至平台单一真相源 `state.pacer` 与遥测快照。
fn sync_window_context_frame_pacing<A: Application>(
    ctx: &mut WindowContext<A>,
    state: &mut PlatformState,
    now: Instant,
) {
    let pending_cfg = ctx.runtime.context_mut().take_pending_frame_pacing_config();
    let interactive = ctx.runtime.context_mut().take_pending_interactive_notify();
    let actual_mode = ctx.swapchain.as_ref().map(Swapchain::present_mode);
    if unbound_platform::apply_frame_pacing_context_sync(
        &mut state.pacer,
        pending_cfg,
        interactive,
        actual_mode,
        now,
    ) {
        ctx.swapchain_dirty = true;
    }
    ctx.sync_mirror_from_platform_pacer(&state.pacer);
    ctx.runtime
        .context_mut()
        .sync_frame_pacing_telemetry(state.pacer.telemetry(now));
    ctx.runtime
        .context_mut()
        .sync_frame_headroom(state.pacer.frame_headroom(now));
}

impl<A: Application> WindowHostDriver for MultiWindowCoordinator<A> {
    type App = A;

    fn is_popup_window(&self, window: &NativeWindow) -> bool {
        window.is_popup() || self.resolve_popup_window(window).is_some()
    }

    fn is_prewarmed_tray_window(&self, window_id: WindowId) -> bool {
        self.tray_menu_host.is_prewarmed_window(window_id)
    }

    fn resolve_devtools_host_runtime_mut(
        &mut self,
        window_id: WindowId,
    ) -> Option<(&mut AppRuntime<Self::App>, &str)> {
        let &host_id = self.devtools_window_to_target.get(&window_id)?;
        let host_ctx = self.registry.get_mut(host_id)?;
        Some((&mut host_ctx.runtime, host_ctx.config.title.as_str()))
    }

    fn resolve_host_runtime_mut(
        &mut self,
        window_id: WindowId,
    ) -> Option<(&mut AppRuntime<Self::App>, &str)> {
        let ctx = self.registry.get_mut(window_id)?;
        Some((&mut ctx.runtime, ctx.config.title.as_str()))
    }

    fn on_attach_waker(&mut self, waker: &Arc<dyn Fn() + Send + Sync>) {
        self.waker = Some(Arc::clone(waker));
    }

    fn for_each_runtime_mut(&mut self, mut f: impl FnMut(&mut AppRuntime<Self::App>)) {
        for slot in self.registry.iter_mut() {
            f(&mut slot.context.runtime);
        }
    }

    fn has_urgent_wake(&self) -> bool {
        self.registry.iter().any(|slot| {
            slot.context.deferred_reveal.is_pending()
                || slot.context.deferred_hide.is_pending()
                || slot.context.content_shield.requires_high_priority_redraw()
        })
    }

    fn next_runtime_wake_at(&self, now: Instant) -> Option<Instant> {
        // 仅汇总各未挂起窗口的离散应用定时器；帧节拍唤醒由平台层 `compute_global_next_wake(&state.pacer)`
        // 作为单一真相源统一计算，避免 `ctx.pacer` 与 `state.pacer` 双实例相位漂移。
        self.registry
            .iter()
            .filter(|slot| !slot.context.is_suspended())
            .filter_map(|slot| slot.context.runtime.next_wake_in().map(|d| now + d))
            .min()
    }

    fn extra_next_wake(&self, _now: Instant) -> Option<Instant> {
        crate::resource::ResourceRegistry::global()
            .has_idle_reclaim_owners()
            .then_some(self.last_resource_reclaim_tick + Self::RESOURCE_IDLE_RECLAIM_INTERVAL)
    }

    fn take_pending_popup_syncs_slot(&mut self) -> Vec<(u64, PopupWindowConfig)> {
        core::mem::take(&mut self.pending_popup_syncs)
    }

    fn take_pending_popup_closes_slot(&mut self) -> Vec<u64> {
        core::mem::take(&mut self.pending_popup_closes)
    }

    fn take_pending_app_window_request(&mut self) -> Option<WindowConfig> {
        if let Some(req) = self.pending_windows.pop_front() {
            let config = req.config.clone();
            self.pending_created_configs.push_back(req);
            return Some(config);
        }
        None
    }

    fn has_gpu_surface_for_aux_windows(&self) -> bool {
        self.shared_gpu.is_some()
    }

    fn take_pending_devtools_window_request(&mut self) -> Option<WindowConfig> {
        let next_devtools_host = self.registry.iter().find_map(|slot| {
            let host_id = slot.id;
            let wants = slot.context.runtime.devtools_wants_undocked_window();
            let already = self.devtools_windows.contains_key(&host_id)
                || self.pending_devtools_creations.contains(&host_id);
            (wants && !already).then(|| (host_id, slot.context.config.title.clone()))
        });
        if let Some((host_id, title)) = next_devtools_host {
            let token = WindowLaunchToken::next();
            self.pending_devtools_creations.push_back(host_id);
            return Some(
                crate::devtools_window::devtools_window_config(&title).with_launch_token(token),
            );
        }
        None
    }

    fn take_pending_tray_prewarm_request(&mut self) -> Option<WindowConfig> {
        if self
            .tray_menu_host
            .should_prewarm(self.has_live_tray(), self.has_custom_menu_capable_tray())
        {
            let token = WindowLaunchToken::next();
            self.tray_menu_host.mark_prewarm_requested(token);
            return Some(TrayCustomMenuHost::prewarm_window_config().with_launch_token(token));
        }
        None
    }

    fn take_pending_window_closes_slot(&mut self) -> Vec<WindowId> {
        let _ = self.drain_deferred_window_closes();
        core::mem::take(&mut self.pending_window_close_requests)
    }

    fn take_pending_floating_syncs_slot(&mut self) -> Vec<(WindowId, FloatingLiveSync)> {
        MultiWindowCoordinator::take_pending_floating_syncs(self)
    }

    fn take_pending_shield_syncs_slot(&mut self) -> Vec<(WindowId, PendingShieldLiveSync)> {
        MultiWindowCoordinator::take_pending_shield_syncs(self)
    }

    fn take_pending_window_activations_slot(&mut self) -> Vec<WindowId> {
        MultiWindowCoordinator::take_pending_window_activations(self)
    }

    fn before_event_or_frame(&mut self, now: Instant) {
        self.maybe_tick_resource_idle_reclaim(now);
    }

    fn handle_host_event(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        event: PlatformEvent,
    ) -> Flow {
        self.handle_window_event(state, window, event)
    }

    fn handle_host_frame(&mut self, state: &mut PlatformState, window: &NativeWindow) -> Flow {
        self.handle_window_frame(state, window)
    }
}

impl<A: Application> PlatformApp for MultiWindowCoordinator<A> {
    fn accessibility_update_for_window(
        &mut self,
        window: &NativeWindow,
    ) -> Option<accesskit::TreeUpdate> {
        drive_accessibility_update_for_window(self, window)
    }

    fn accessibility_action(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        request: unbound_platform::A11yRequest,
    ) -> Flow {
        drive_accessibility_action(self, state, window, request)
    }

    fn attach_waker(&mut self, waker: Arc<dyn Fn() + Send + Sync>) {
        drive_attach_waker(self, waker);
    }

    fn is_internal_drag_active(&self) -> bool {
        MultiWindowCoordinator::is_internal_drag_active(self)
    }

    fn on_elevated_drag_hover(
        &mut self,
        window: &NativeWindow,
        hovering: bool,
        cursor_screen: (i32, i32),
    ) {
        let id = WindowId(window.id().0 as u64);
        if !self.drag_arbitrator.allows_file_drop_zone() {
            return;
        }
        let client_screen = window.client_rect_on_screen();
        let (lx, ly) = screen_physical_to_client_logical(
            cursor_screen.0,
            cursor_screen.1,
            client_screen.x,
            client_screen.y,
            window.scale_factor(),
        );
        let external = unbound_workspace::ActiveDragKind::DataDrag {
            source_window: None,
            is_external: true,
        };
        if hovering {
            let _ = self.drag_arbitrator.try_begin(external);
        } else {
            let _ = self.drag_arbitrator.end(external);
            self.tab_hover_timer.reset();
            self.active_drag_hud = None;
        }
        if let Some(ctx) = self.registry.get_mut(id) {
            let _ = ctx.runtime.notify_elevated_drag_hover(
                hovering,
                Some(Vec2::new(lx, ly)),
                cursor_screen,
            );
            ctx.note_pending_pacer_immediate();
        }
        window.request_redraw();
    }

    fn on_inbound_drag_payload(&mut self, window: &NativeWindow, event: &InboundDragEvent) {
        let id = WindowId(window.id().0 as u64);
        if !self.drag_arbitrator.allows_file_drop_zone() {
            return;
        }
        let external = unbound_workspace::ActiveDragKind::DataDrag {
            source_window: None,
            is_external: true,
        };
        match event.phase {
            InboundDragPhase::Hover => {
                let _ = self.drag_arbitrator.try_begin(external);
            }
            InboundDragPhase::Drop | InboundDragPhase::Leave => {
                let _ = self.drag_arbitrator.end(external);
                self.tab_hover_timer.reset();
                self.active_drag_hud = None;
            }
        }
        if let Some(ctx) = self.registry.get_mut(id) {
            let _ = ctx.runtime.notify_inbound_drag_event(event.clone());
            ctx.note_pending_pacer_immediate();
        }
        window.request_redraw();
    }

    fn next_wake(&self) -> Option<Instant> {
        drive_next_wake(self)
    }

    fn resumed(&mut self, state: &mut PlatformState, window: &NativeWindow) {
        if window.is_popup() || self.resolve_popup_window(window).is_some() {
            return;
        }
        self.startup_trace
            .mark(crate::startup_trace::StartupMilestone::WindowCreated);
        let config = self.primary_config.clone();
        self.attach_window_gpu(state, window, config, Some(self.primary_host_capabilities));
    }

    fn window_created(&mut self, state: &mut PlatformState, window: &NativeWindow) {
        if window.is_popup() || self.resolve_popup_window(window).is_some() {
            if let Some((popup_id, owner_id)) = self.resolve_popup_window(window) {
                let popup_win_id = platform_window_id(window);
                self.native_popup_owners
                    .insert(popup_win_id, (popup_id, owner_id));
                if let Some(owner_ctx) = self.registry.get_mut(owner_id) {
                    let _ = owner_ctx
                        .popup_host
                        .bind_native_window(popup_id, popup_win_id);
                }
            }
            return;
        }
        if !self.pending_devtools_creations.is_empty() && self.pending_created_configs.is_empty() {
            if let Some(host_id) = self.pending_devtools_creations.pop_front() {
                if let (Some(shared_gpu), Some(host_ctx)) = (
                    self.shared_gpu.as_ref().map(Arc::clone),
                    self.registry.get(host_id),
                ) {
                    let target_title = host_ctx.config.title.clone();
                    match crate::devtools_window::DevToolsWindowSurface::create(
                        shared_gpu,
                        window,
                        &target_title,
                    ) {
                        Ok(devtools_surface) => {
                            let dt_wid = devtools_surface.window_id();
                            self.devtools_windows.insert(host_id, devtools_surface);
                            self.devtools_window_to_target.insert(dt_wid, host_id);
                            if let Some(host_ctx) = self.registry.get_mut(host_id) {
                                host_ctx.runtime.reset_undocked_devtools_accessibility();
                            }
                            #[cfg(feature = "control-plane")]
                            if let Some(ref gw) = self.control_gateway {
                                gw.bind_undocked_devtools_host(dt_wid.0, host_id.0);
                            }
                            window.request_redraw();
                        }
                        Err(err) => {
                            eprintln!("[unbound-app] {err}");
                        }
                    }
                }
            }
            return;
        }
        if self.tray_menu_host.is_prewarm_pending() && self.pending_created_configs.is_empty() {
            let tray_win_id = platform_window_id(window);
            self.tray_menu_host.bind_prewarmed_window(tray_win_id);
            if let Some(shared_gpu) = self.shared_gpu.as_ref().map(Arc::clone) {
                match TrayMenuWindowSurface::new(shared_gpu, window) {
                    Ok(tray_surface) => {
                        self.tray_menu_surface = Some(tray_surface);
                    }
                    Err(err) => {
                        eprintln!("[unbound-app] {err}");
                    }
                }
            }
            return;
        }
        let req = self
            .pending_created_configs
            .pop_front()
            .unwrap_or_else(|| PendingWindowRequest::plain(self.primary_config.clone()));
        let new_id = platform_window_id(window);
        let defer_ghost_show = req.defer_show_on_first_frame;
        self.attach_window_gpu(state, window, req.config, req.host_capabilities);
        if defer_ghost_show && let Some(ctx) = self.registry.get_mut(new_id) {
            let now = Instant::now();
            ctx.deferred_show_on_first_frame = true;
            ctx.set_pacer_visible(true);
            state.pacer.set_visible(true);
            state.pacer.request_immediate(now);
            window.request_redraw();
            self.registry.set_visible(new_id, false);
        }
        if let Some((requester_id, tag)) = req.floating_origin {
            if self.registry.get(new_id).is_some() {
                self.floating_window_owners.insert(new_id, requester_id);
                if let Some(requester_ctx) = self.registry.get_mut(requester_id) {
                    let _ = requester_ctx
                        .runtime
                        .dispatch(crate::AppEvent::FloatingWindowCreated { tag, id: new_id });
                    requester_ctx.note_pending_pacer_activity();
                }
                // 立即排空请求方在 FloatingWindowCreated 中发出的指令（如松手隐藏/关闭），
                // 并即时同步至新窗，消除创建期 1 帧闪现。
                let close_targets = self.route_window_commands(requester_id);
                for target in close_targets {
                    if self.close_window(target) {
                        self.pending_window_close_requests.push(target);
                    }
                }
                self.flush_shield_live_sync(new_id, state, window);
                self.flush_floating_live_sync(new_id, window);
            }
        }
    }

    fn window_closing(&mut self, window: &NativeWindow) {
        let id = platform_window_id(window);
        if let Some((popup_id, owner_id)) = self
            .native_popup_owners
            .remove(&id)
            .or_else(|| self.resolve_popup_window(window))
        {
            if let Some(owner_ctx) = self.registry.get_mut(owner_id) {
                let _ = owner_ctx.popup_host.close_popup(popup_id);
            }
            return;
        }
        if window.is_popup() {
            return;
        }
        if let Some(host_id) = self.devtools_window_to_target.remove(&id) {
            if let Some(mut surf) = self.devtools_windows.remove(&host_id) {
                surf.wait_all_in_flight_and_unbind_preview();
                surf.destroy();
            }
            #[cfg(feature = "control-plane")]
            if let Some(ref gw) = self.control_gateway {
                gw.unbind_undocked_devtools_host(id.0);
            }
            if let Some(host_ctx) = self.registry.get_mut(host_id) {
                host_ctx.runtime.reset_undocked_devtools_accessibility();
                if host_ctx.runtime.devtools_wants_undocked_window() {
                    host_ctx.runtime.inspector_mut().close();
                    host_ctx.note_pending_pacer_activity();
                }
            }
            return;
        }
        if self.tray_menu_host.unbind_prewarmed_window(id) {
            if let Some(tray_surface) = self.tray_menu_surface.take() {
                tray_surface.destroy();
            }
            self.tray_menu_owner = None;
            self.tray_menu_shown = false;
            self.tray_menu_last_rect = None;
            self.tray_menu_dirty = false;
            return;
        }
        let _ = self.close_window(id);
    }

    fn take_window_request(&mut self) -> Option<WindowConfig> {
        drive_take_window_request(self)
    }

    fn take_window_close_requests(&mut self) -> Vec<WindowId> {
        drive_take_window_close_requests(self)
    }

    fn take_pending_floating_syncs(&mut self) -> Vec<(WindowId, FloatingLiveSync)> {
        drive_take_pending_floating_syncs(self)
    }

    fn take_pending_shield_syncs(&mut self) -> Vec<(WindowId, PendingShieldLiveSync)> {
        drive_take_pending_shield_syncs(self)
    }

    fn take_pending_window_activations(&mut self) -> Vec<WindowId> {
        drive_take_pending_window_activations(self)
    }

    fn take_popup_sync_requests(&mut self) -> Vec<(u64, PopupWindowConfig)> {
        drive_take_popup_sync_requests(self)
    }

    fn take_popup_close_requests(&mut self) -> Vec<u64> {
        drive_take_popup_close_requests(self)
    }

    fn event(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        event: PlatformEvent,
    ) -> Flow {
        drive_event(self, state, window, event)
    }

    fn frame(&mut self, state: &mut PlatformState, window: &NativeWindow) -> Flow {
        drive_frame(self, state, window)
    }
}

impl<A: Application> MultiWindowCoordinator<A> {
    fn handle_window_event(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        event: PlatformEvent,
    ) -> Flow {
        let id = platform_window_id(window);
        if let Some(&host_id) = self.devtools_window_to_target.get(&id) {
            let mut needs_redraw = false;
            let (dt_vp, dt_scale) = self
                .devtools_windows
                .get(&host_id)
                .map_or((Vec2::new(960.0, 640.0), 1.0), |s| {
                    (s.viewport(), s.scale())
                });
            match &event {
                PlatformEvent::Resized(extent) | PlatformEvent::RecreateSwapchain(extent) => {
                    let next_scale = (window.scale_factor() as f32).clamp(0.5, 4.0);
                    if let Some(surf) = self.devtools_windows.get_mut(&host_id) {
                        surf.resize(extent.width, extent.height, next_scale);
                    }
                    needs_redraw = true;
                }
                PlatformEvent::ScaleFactorChanged(sf) => {
                    let size = window.inner_size();
                    if let Some(surf) = self.devtools_windows.get_mut(&host_id) {
                        surf.resize(size.width, size.height, (*sf as f32).clamp(0.5, 4.0));
                    }
                    needs_redraw = true;
                }
                PlatformEvent::Focused(focused) => {
                    if let Some(surf) = self.devtools_windows.get_mut(&host_id) {
                        surf.set_window_focused(*focused);
                    }
                    if let Some(host_ctx) = self.registry.get_mut(host_id) {
                        host_ctx
                            .runtime
                            .set_devtools_undocked_window_focused(*focused);
                        let ime_allowed = host_ctx.runtime.is_devtools_undocked_ime_allowed();
                        if let Some(surf) = self.devtools_windows.get_mut(&host_id) {
                            surf.sync_ime(window, ime_allowed);
                            let area = host_ctx
                                .runtime
                                .devtools_undocked_ime_cursor_area(surf.scale());
                            surf.sync_ime_cursor_area(window, area);
                        }
                        host_ctx.note_pending_pacer_activity();
                    }
                    #[cfg(feature = "control-plane")]
                    if *focused && let Some(ref gw) = self.control_gateway {
                        gw.set_focused_window(id.0);
                    }
                    needs_redraw = true;
                }
                PlatformEvent::RedrawRequested => {
                    if let Some(surf) = self.devtools_windows.get_mut(&host_id) {
                        surf.mark_dirty();
                    }
                }
                PlatformEvent::CursorMoved { x, y } => {
                    let logical_event = PlatformEvent::CursorMoved {
                        x: *x / f64::from(dt_scale),
                        y: *y / f64::from(dt_scale),
                    };
                    if let Some(host_ctx) = self.registry.get_mut(host_id) {
                        if host_ctx
                            .runtime
                            .handle_undocked_devtools_window_event(&logical_event, dt_vp)
                        {
                            host_ctx.note_pending_pacer_activity();
                            needs_redraw = true;
                        }
                    }
                }
                _ => {
                    if let Some(host_ctx) = self.registry.get_mut(host_id) {
                        if host_ctx
                            .runtime
                            .handle_undocked_devtools_window_event(&event, dt_vp)
                        {
                            host_ctx.note_pending_pacer_activity();
                            needs_redraw = true;
                        }
                    }
                }
            }
            if let Some(host_ctx) = self.registry.get_mut(host_id)
                && host_ctx.runtime.take_pending_devtools_window_drag()
            {
                let _ = window.drag_window();
            }
            self.sync_devtools_coordination();
            if needs_redraw {
                if let Some(&active_host) = self.devtools_window_to_target.get(&id) {
                    if let Some(surf) = self.devtools_windows.get_mut(&active_host) {
                        surf.mark_dirty();
                        window.request_redraw();
                    }
                }
            }
            return Flow::Continue;
        }
        if self.tray_menu_host.is_prewarmed_window(id) {
            let scale = self
                .tray_menu_host
                .active_scale_factor()
                .unwrap_or_else(|| (window.scale_factor() as f32).clamp(0.5, 4.0));
            match event {
                PlatformEvent::CursorMoved { x, y } => {
                    let logical = Vec2::new(x as f32 / scale, y as f32 / scale);
                    self.tray_menu_pointer = logical;
                    if let Some(surf) = self.tray_menu_surface.as_mut() {
                        surf.pointer = logical;
                    }
                    if self.tray_menu_host.handle_pointer_move(logical) {
                        self.tray_menu_dirty = true;
                        window.request_redraw();
                    }
                }
                PlatformEvent::MouseInput {
                    state: ButtonState::Pressed,
                    button: MouseButton::Left,
                } => {
                    if let Some(owner_id) = self.tray_menu_owner {
                        if let Some(owner_ctx) = self.registry.get(owner_id) {
                            let host = owner_ctx.runtime.tray_host();
                            let _ = self
                                .tray_menu_host
                                .handle_pointer_click(&host, self.tray_menu_pointer);
                        }
                    } else {
                        self.tray_menu_host.dismiss();
                    }
                    if !self.tray_menu_host.is_open() {
                        self.hide_tray_menu_window(state, window);
                    } else {
                        self.tray_menu_dirty = true;
                        window.request_redraw();
                    }
                }
                PlatformEvent::KeyInput {
                    state: ButtonState::Pressed,
                    key,
                    ..
                } => {
                    if let Some(ck) = translate_tray_context_key(&key) {
                        if let Some(owner_id) = self.tray_menu_owner {
                            if let Some(owner_ctx) = self.registry.get(owner_id) {
                                let host = owner_ctx.runtime.tray_host();
                                let _ = self.tray_menu_host.handle_key(&host, ck);
                            }
                        } else {
                            self.tray_menu_host.dismiss();
                        }
                        if !self.tray_menu_host.is_open() {
                            self.hide_tray_menu_window(state, window);
                        } else {
                            self.tray_menu_dirty = true;
                            window.request_redraw();
                        }
                    }
                }
                PlatformEvent::Focused(false) => {
                    if self.tray_menu_host.handle_focus_lost() {
                        self.hide_tray_menu_window(state, window);
                    }
                }
                PlatformEvent::CloseRequested => {
                    self.tray_menu_host.dismiss();
                    self.hide_tray_menu_window(state, window);
                }
                PlatformEvent::Resized(_) | PlatformEvent::RecreateSwapchain(_) => {
                    if let Some(surf) = self.tray_menu_surface.as_mut() {
                        surf.swapchain_dirty = true;
                    }
                    if self.tray_menu_host.is_open() {
                        self.tray_menu_dirty = true;
                    }
                }
                PlatformEvent::RedrawRequested if self.tray_menu_host.is_open() => {
                    self.tray_menu_dirty = true;
                }
                _ => {}
            }
            return Flow::Continue;
        }
        if window.is_popup() || self.resolve_popup_window(window).is_some() {
            let Some((popup_id, owner_id)) = self.resolve_popup_window(window) else {
                return Flow::Continue;
            };
            let live_rect = window.client_rect_on_screen();
            if let Some(owner_ctx) = self.registry.get_mut(owner_id) {
                let popup_rect = if live_rect.width > 0 && live_rect.height > 0 {
                    live_rect
                } else {
                    owner_ctx
                        .popup_host
                        .get(popup_id)
                        .map_or(live_rect, |entry| entry.config.screen_rect)
                };
                match event {
                    PlatformEvent::CursorMoved { x, y } => {
                        let scale = owner_ctx.runtime.context().effective_scale().max(0.01);
                        let main_phys_x =
                            x as f32 + (popup_rect.x - owner_ctx.screen_origin.0) as f32;
                        let main_phys_y =
                            y as f32 + (popup_rect.y - owner_ctx.screen_origin.1) as f32;
                        owner_ctx.pointer = Vec2::new(main_phys_x / scale, main_phys_y / scale);
                        let dirty = owner_ctx.runtime.pointer_move(owner_ctx.pointer);
                        let _ = crate::apply_pointer_move_frame_pacing(
                            &mut state.pacer,
                            dirty,
                            Instant::now(),
                        );
                        if dirty != crate::DirtyFlags::NONE {
                            owner_ctx.note_pending_pacer_activity();
                        }
                    }
                    PlatformEvent::MouseInput {
                        state: btn_state,
                        button,
                    } => {
                        if let Some(btn) = translate_pointer_button(button) {
                            if btn_state == ButtonState::Pressed {
                                owner_ctx.runtime.pointer_down(owner_ctx.pointer, btn);
                            } else {
                                owner_ctx.runtime.pointer_up(owner_ctx.pointer, btn);
                            }
                            state.pacer.note_activity(Instant::now());
                            owner_ctx.note_pending_pacer_activity();
                        }
                    }
                    PlatformEvent::MouseWheel { delta_x, delta_y } => {
                        state.pacer.note_activity(Instant::now());
                        owner_ctx.note_pending_pacer_activity();
                        owner_ctx
                            .runtime
                            .wheel(owner_ctx.pointer, Vec2::new(delta_x as f32, delta_y as f32));
                    }
                    PlatformEvent::CaptureLost => {
                        if !owner_ctx.runtime.is_outbound_drag_active() {
                            let _ = owner_ctx.runtime.cancel_pointer();
                        }
                        state.pacer.note_activity(Instant::now());
                        owner_ctx.note_pending_pacer_activity();
                    }
                    PlatformEvent::CloseRequested => {
                        let _ = owner_ctx.popup_host.close_popup(popup_id);
                        let _ = owner_ctx.runtime.notify_native_popup_dismissed(popup_id);
                        state.pacer.note_activity(Instant::now());
                        owner_ctx.note_pending_pacer_activity();
                    }
                    _ => {}
                }
                if owner_ctx.runtime.dirty() != crate::DirtyFlags::NONE && !owner_ctx.is_suspended()
                {
                    let now = Instant::now();
                    owner_ctx.note_pending_pacer_immediate();
                    state.pacer.request_immediate(now);
                    window.request_redraw();
                }
            }
            return Flow::Continue;
        }
        let close_snapshot = matches!(event, PlatformEvent::CloseRequested)
            .then(|| (self.visible_window_count(), self.has_live_tray()));
        let host_drag_active = self.is_drag_proxy_active();
        let Some(ctx) = self.registry.get_mut(id) else {
            return Flow::Continue;
        };
        ctx.flush_pending_to_platform_pacer(&mut state.pacer, Instant::now());
        let os_scale = ctx.sync_os_scale(window);
        let focused_event = if let PlatformEvent::Focused(focused) = &event {
            Some(*focused)
        } else {
            None
        };
        let mut drag_move_local: Option<Vec2> = None;
        let mut drag_finish_cancelled: Option<bool> = None;
        let mut geometry_changed = false;
        let mut visibility_changed: Option<bool> = None;
        let mut force_close_self = false;
        let mut from_close_requested_dispatch = false;
        let mut fallback_close_on_unhandled = false;
        let mut tray_appearance_sync: Option<bool> = None;
        match event {
            PlatformEvent::Resized(_) => {
                if window.is_minimized() {
                    return Flow::Continue;
                }
                let size = window.inner_size();
                if size.width > 0 && size.height > 0 {
                    let maximized = window.is_maximized();
                    let client_screen = window.client_rect_on_screen();
                    let (outer_x, outer_y) = window
                        .outer_position()
                        .unwrap_or((client_screen.x, client_screen.y));
                    let outer = ScreenRect::new(
                        outer_x,
                        outer_y,
                        client_screen.width.max(size.width).max(1),
                        client_screen.height.max(size.height).max(1),
                    );
                    if ctx.apply_resized_geometry(
                        size.width,
                        size.height,
                        os_scale,
                        maximized,
                        outer,
                        window.normal_bounds(),
                    ) {
                        geometry_changed = true;
                    }
                }
            }
            PlatformEvent::RecreateSwapchain(_) => {
                ctx.swapchain_dirty = true;
            }
            PlatformEvent::CursorMoved { x, y } => {
                let effective_scale = ctx.runtime.context().effective_scale();
                ctx.pointer = Vec2::new(x as f32 / effective_scale, y as f32 / effective_scale);
                let dirty = ctx.runtime.pointer_move(ctx.pointer);
                let _ =
                    crate::apply_pointer_move_frame_pacing(&mut state.pacer, dirty, Instant::now());
                drag_move_local = Some(ctx.pointer);
            }
            PlatformEvent::MouseInput {
                state: btn_state,
                button,
            } => {
                if let Some(btn) = translate_pointer_button(button) {
                    if btn_state == ButtonState::Pressed {
                        ctx.runtime.pointer_down(ctx.pointer, btn);
                    } else {
                        ctx.runtime.pointer_up(ctx.pointer, btn);
                        if btn == PointerButton::Left {
                            drag_finish_cancelled = Some(false);
                        }
                    }
                    state.pacer.note_activity(Instant::now());
                }
            }
            PlatformEvent::MouseWheel { delta_x, delta_y } => {
                state.pacer.note_activity(Instant::now());
                let prev_scale = ctx.runtime.context().ui_scale;
                let was_osd_visible = ctx.runtime.context().is_scale_osd_visible();
                let _ = ctx
                    .runtime
                    .wheel(ctx.pointer, Vec2::new(delta_x as f32, delta_y as f32));
                let next_scale = ctx.runtime.context().ui_scale;
                let scale_changed = (next_scale - prev_scale).abs() > 1e-4;
                let osd_woke = !was_osd_visible && ctx.runtime.context().is_scale_osd_visible();
                if scale_changed || osd_woke {
                    if scale_changed {
                        let size = window.inner_size();
                        ctx.runtime.sync_physical_viewport(
                            Vec2::new(size.width.max(1) as f32, size.height.max(1) as f32),
                            os_scale,
                        );
                        let _ = ctx
                            .runtime
                            .dispatch(crate::AppEvent::UiScaleChanged { scale: next_scale });
                    }
                    window.request_redraw();
                }
            }
            PlatformEvent::KeyInput {
                state: key_state,
                key,
                repeat,
                ..
            } => {
                let app_k = translate_app_key(&key);
                let pressed = key_state == ButtonState::Pressed;
                let modifiers = translate_modifiers(ctx.modifiers);
                state.pacer.note_activity(Instant::now());
                let _ =
                    dispatch_platform_key_input(&mut ctx.runtime, &key, pressed, modifiers, repeat);
                if pressed && app_k == AppKey::Escape {
                    drag_finish_cancelled = Some(true);
                }
            }
            PlatformEvent::ModifiersChanged(modifiers) => {
                let prev = ctx.modifiers;
                ctx.modifiers = modifiers;
                let translated = translate_modifiers(modifiers);
                let dirty = ctx
                    .runtime
                    .notify_modifiers_changed_with_active_drag(translated, host_drag_active);
                if prev != modifiers && dirty != crate::DirtyFlags::NONE {
                    state.pacer.note_activity(Instant::now());
                }
                if prev != modifiers && host_drag_active {
                    drag_move_local = Some(ctx.pointer);
                }
            }
            PlatformEvent::Ime(ime) => match ime {
                ImeEvent::Preedit(text, selection) => {
                    ctx.runtime.ime(ImeUpdate {
                        enabled: true,
                        preedit: text,
                        cursor_range: selection,
                        commit: None,
                        cancelled: false,
                    });
                }
                ImeEvent::Commit(text) => {
                    ctx.runtime.ime(ImeUpdate {
                        enabled: false,
                        preedit: String::new(),
                        cursor_range: None,
                        commit: Some(text),
                        cancelled: false,
                    });
                }
                ImeEvent::Disabled => {
                    ctx.runtime.ime(ImeUpdate {
                        enabled: false,
                        preedit: String::new(),
                        cursor_range: None,
                        commit: None,
                        cancelled: true,
                    });
                }
                ImeEvent::Enabled => {}
            },
            PlatformEvent::ScaleFactorChanged(scale) => {
                let new_os_scale = (scale as f32).clamp(0.5, 4.0);
                ctx.os_scale = new_os_scale;
                if let Some(metrics) = &ctx.frame_metrics {
                    metrics.set_scale_factor(new_os_scale);
                }
                let size = window.inner_size();
                ctx.runtime.sync_physical_viewport(
                    Vec2::new(size.width.max(1) as f32, size.height.max(1) as f32),
                    new_os_scale,
                );
                ctx.swapchain_dirty = true;
                ctx.set_os_scale(new_os_scale);
                geometry_changed = true;
                window.request_redraw();
            }
            PlatformEvent::ThemeChanged { dark } => {
                ctx.runtime.context_mut().update_os_dark_mode(dark);
                if ctx.runtime.follows_system_theme() {
                    ctx.runtime.set_theme(if dark {
                        ThemeKind::Dark
                    } else {
                        ThemeKind::Light
                    });
                }
                ctx.sync_appearance(window);
                tray_appearance_sync = Some(true);
            }
            PlatformEvent::SystemAccentChanged { color } => {
                let accent =
                    unbound_math::Color::from_srgb8(color[0], color[1], color[2], color[3]);
                let _ = ctx.runtime.notify_system_accent_changed(accent);
                ctx.sync_appearance(window);
                window.request_redraw();
                tray_appearance_sync = Some(true);
            }
            PlatformEvent::TransparencyChanged { enabled } => {
                let _ = ctx.runtime.notify_system_transparency_changed(enabled);
                ctx.sync_appearance(window);
                window.request_redraw();
                tray_appearance_sync = Some(false);
            }
            PlatformEvent::WallpaperChanged => {
                let _ = ctx.runtime.notify_system_wallpaper_changed();
                window.request_redraw();
            }
            PlatformEvent::DisplayTopologyChanged => {
                let now = Instant::now();
                sync_window_context_refresh_rate(ctx, state, window, now);
                let _ = ctx.runtime.notify_display_topology_changed();
                state.pacer.request_frame(now);
            }
            PlatformEvent::MonitorChanged { monitor_id } => {
                let now = Instant::now();
                sync_window_context_refresh_rate(ctx, state, window, now);
                let _ = ctx.runtime.notify_monitor_changed(monitor_id);
                state.pacer.request_frame(now);
            }
            PlatformEvent::VirtualDesktopChanged => {
                let _ = ctx.runtime.notify_virtual_desktop_changed();
                window.request_redraw();
            }
            PlatformEvent::SystemSession(session) => {
                if ctx.apply_system_session_event_on_window(&mut state.pacer, session, Some(window))
                {
                    window.request_redraw();
                }
            }
            PlatformEvent::HighContrastChanged { enabled } => {
                let _ = ctx.runtime.notify_high_contrast_changed(enabled);
                ctx.sync_appearance(window);
                window.request_redraw();
                tray_appearance_sync = Some(true);
            }
            PlatformEvent::LocaleFormatChanged => {
                if ctx.runtime.notify_locale_format_changed() != DirtyFlags::NONE {
                    window.request_redraw();
                }
            }
            PlatformEvent::FileHover(ev) => {
                if self.drag_arbitrator.allows_file_drop_zone() {
                    let external = unbound_workspace::ActiveDragKind::DataDrag {
                        source_window: None,
                        is_external: true,
                    };
                    let _ = self.drag_arbitrator.try_begin(external);
                    let pos = ev.pos.map(|(x, y)| Vec2::new(x, y));
                    let mods = translate_modifiers(ev.modifiers);
                    ctx.runtime.file_hover_with(ev.paths, pos, mods);
                }
            }
            PlatformEvent::FileDrop(ev) => {
                if self.drag_arbitrator.allows_file_drop_zone() {
                    let pos = ev.pos.map(|(x, y)| Vec2::new(x, y));
                    let mods = translate_modifiers(ev.modifiers);
                    ctx.runtime.file_drop_with(ev.paths, pos, mods);
                    let external = unbound_workspace::ActiveDragKind::DataDrag {
                        source_window: None,
                        is_external: true,
                    };
                    let _ = self.drag_arbitrator.end(external);
                    self.tab_hover_timer.reset();
                    self.active_drag_hud = None;
                }
            }
            PlatformEvent::FileHoverCancelled => {
                if self.drag_arbitrator.allows_file_drop_zone() {
                    ctx.runtime.file_hover_cancelled();
                    let external = unbound_workspace::ActiveDragKind::DataDrag {
                        source_window: None,
                        is_external: true,
                    };
                    let _ = self.drag_arbitrator.end(external);
                    self.tab_hover_timer.reset();
                    self.active_drag_hud = None;
                }
            }
            PlatformEvent::Focused(focused) => {
                let no_activate = ctx.config.role != WindowRole::Standard
                    && ctx.config.floating_policy.no_activate;
                if no_activate {
                    ctx.modifiers = Modifiers::default();
                    let _ = ctx.runtime.set_window_focused(false);
                } else {
                    state.pacer.set_focused(focused);
                    ctx.sync_mirror_from_platform_pacer(&state.pacer);
                    if focused {
                        state.pacer.note_activity(Instant::now());
                    } else {
                        ctx.modifiers = Modifiers::default();
                    }
                    let _ = ctx.runtime.set_window_focused(focused);
                }
            }
            PlatformEvent::ActiveChanged(active) => {
                let no_activate = ctx.config.role != WindowRole::Standard
                    && ctx.config.floating_policy.no_activate;
                let effective_active = if no_activate { false } else { active };
                let flags = ctx.runtime.set_window_active(effective_active);
                if flags != DirtyFlags::NONE {
                    state.pacer.note_activity(Instant::now());
                    window.request_redraw();
                }
            }
            PlatformEvent::CaptureLost => {
                if !ctx.runtime.is_outbound_drag_active() {
                    let _ = ctx.runtime.cancel_pointer();
                }
                state.pacer.note_activity(Instant::now());
            }
            PlatformEvent::MinimizeRequested => {
                if ctx.content_shield.policy().intercept_nc_minimize_button
                    || ctx.content_shield.is_active()
                {
                    if !ctx.arm_deferred_minimize(state, window) {
                        ctx.apply_deferred_minimize_completion(state, window);
                    }
                } else {
                    window.set_minimized(true);
                }
            }
            PlatformEvent::Minimized(minimized) => {
                if ctx.apply_minimized_event_on_window(&mut state.pacer, minimized, Some(window)) {
                    window.request_redraw();
                }
                if minimized
                    && ctx.deferred_hide.is_pending()
                    && ctx.finish_deferred_hide_on_window(state, window, true)
                    && !ctx.residency.is_visible()
                {
                    visibility_changed = Some(false);
                }
            }
            PlatformEvent::VisibilityChanged(visible) => {
                visibility_changed = Some(visible);
                if ctx.apply_visibility_changed_event_on_window(
                    &mut state.pacer,
                    visible,
                    Some(window),
                ) {
                    window.request_redraw();
                }
            }
            PlatformEvent::Occluded(occluded) => {
                if ctx.apply_occluded_event_on_window(&mut state.pacer, occluded, Some(window)) {
                    window.request_redraw();
                }
            }
            PlatformEvent::Moved { x, y } => {
                let (outer_x, outer_y) = window.outer_position().unwrap_or((x, y));
                let maximized = window.is_maximized();
                ctx.screen_origin = (x, y);
                ctx.outer_bounds.x = outer_x;
                ctx.outer_bounds.y = outer_y;
                if let Some(native_normal) = window.normal_bounds() {
                    ctx.set_normal_bounds(Some(native_normal));
                } else if !maximized {
                    ctx.set_normal_bounds(Some(ctx.outer_bounds));
                }
                ctx.runtime.context_mut().window_maximized = maximized;
                ctx.runtime.set_window_screen_origin((x, y), id);
                ctx.runtime.set_window_outer_bounds(ctx.outer_bounds);
                let _ = ctx.runtime.window_moved(outer_x, outer_y);
                geometry_changed = true;
            }
            PlatformEvent::CloseRequested => {
                let (visible_count, has_live_tray) = close_snapshot.unwrap_or((1, false));
                let policy = ctx.runtime.window_close_policy();
                match ctx
                    .residency
                    .handle_close_request(policy, visible_count, has_live_tray)
                {
                    crate::CloseAction::HideToTray => {
                        let _ = ctx.deferred_reveal.cancel();
                        let _ = ctx.deferred_hide.cancel();
                        window.set_visible(false);
                        state.pacer.set_visible(false);
                        ctx.sync_mirror_from_platform_pacer(&state.pacer);
                        ctx.was_suspended = true;
                        visibility_changed = Some(false);
                    }
                    crate::CloseAction::Exit => {
                        force_close_self = true;
                    }
                    crate::CloseAction::DispatchToApp => {
                        // 先交由目标窗口应用层拦截或放行；紧随其后的命令排空阶段执行显式关窗命令，
                        // 若策略不为 `Custom`（含 `ExitOnLastWindow` 与 `HideToTray` 多可见窗分支）
                        // 且应用未拦截也未自行关闭/隐藏，则执行兜底关窗。
                        from_close_requested_dispatch = true;
                        let outcome = ctx.runtime.request_close_outcome();
                        state.pacer.note_activity(Instant::now());
                        if policy != crate::WindowClosePolicy::Custom
                            && outcome.propagation != crate::Propagation::Stop
                        {
                            fallback_close_on_unhandled = true;
                        }
                    }
                }
            }
            PlatformEvent::PopupDismissed { id: popup_id } => {
                let _ = ctx.popup_host.close_popup(popup_id);
                let _ = ctx.runtime.notify_native_popup_dismissed(popup_id);
                state.pacer.note_activity(Instant::now());
            }
            PlatformEvent::RedrawRequested => {
                let now = Instant::now();
                state.pacer.request_frame(now);
            }
            _ => {}
        }

        if let Some(renderer) = ctx.renderer.as_mut() {
            let _ = crate::render_capture_store::poll_gpu_capture_readback(
                ctx.runtime.render_captures_mut(),
                renderer,
                Instant::now(),
            );
        }
        let console_updated = ctx.runtime.poll_console_updates();
        if console_updated {
            if let Some(surf) = self.devtools_windows.get_mut(&id) {
                surf.mark_dirty();
            }
        }
        let capture_one_shot_redraw = !state.pacer.is_suspended()
            && ctx
                .runtime
                .render_captures_mut()
                .take_pending_redraw_request();
        let mut dirty = ctx.runtime.dirty() != crate::DirtyFlags::NONE || capture_one_shot_redraw;
        if let Some(theme_changed) = tray_appearance_sync {
            self.sync_open_tray_menu_appearance(id, theme_changed);
        }
        if let Some(focused) = focused_event {
            if !self.is_window_no_activate(id) {
                if focused {
                    self.focused_window_id = Some(id);
                    self.record_window_activated(id);
                    #[cfg(feature = "control-plane")]
                    if let Some(ref gw) = self.control_gateway {
                        gw.set_focused_window(id.0);
                    }
                } else if self.focused_window_id == Some(id) {
                    self.focused_window_id = None;
                }
            }
        }
        if geometry_changed {
            self.geometries_dirty = true;
            self.sync_all_window_geometries_to_runtimes();
        }
        let _ = (drag_move_local, drag_finish_cancelled);
        if let Some(visible) = visibility_changed {
            self.registry.set_visible(id, visible);
        }
        if force_close_self {
            window.request_close();
            if self.close_window(id) {
                self.pending_window_close_requests.push(id);
            }
            if self.registry.is_empty() {
                return Flow::Exit;
            }
            return Flow::Continue;
        }
        if from_close_requested_dispatch {
            // `CloseRequested` 同帧须先以防重入护栏排空窗口命令并结算兜底关窗，
            // 再执行托盘事件排空，避免托盘排空提前消耗命令并击穿防重入或误触发默认强关。
            self.flush_shield_live_sync(id, state, window);
            self.flush_floating_live_sync(id, window);
            let (cmd_flow, _, handled_close_or_hide) =
                self.drain_window_commands_live_inner(id, state, window, false);
            if cmd_flow == Flow::Exit {
                return Flow::Exit;
            }
            if fallback_close_on_unhandled
                && !handled_close_or_hide
                && self.registry.get(id).is_some()
            {
                window.request_close();
                if self.close_window(id) {
                    self.pending_window_close_requests.push(id);
                }
                if self.registry.is_empty() {
                    return Flow::Exit;
                }
                return Flow::Continue;
            }
            let (tray_dirty, tray_flow) = self.drain_tray_and_sync_residency(id, state, window);
            if tray_dirty {
                dirty = true;
            }
            if tray_flow == Flow::Exit {
                return Flow::Exit;
            }
        } else {
            let (tray_dirty, tray_flow) = self.drain_tray_and_sync_residency(id, state, window);
            if tray_dirty {
                dirty = true;
            }
            if tray_flow == Flow::Exit {
                return Flow::Exit;
            }
            self.flush_shield_live_sync(id, state, window);
            self.flush_floating_live_sync(id, window);
            let (cmd_flow, _, _) = self.drain_window_commands_live_inner(id, state, window, true);
            if cmd_flow == Flow::Exit {
                return Flow::Exit;
            }
        }
        let _ = self.poll_deferred_hide_timeout(id, Instant::now(), state, window);
        if self.should_exit_windowless_now() {
            return self.prepare_app_exit_live();
        }
        let event_now = Instant::now();
        if let Some(ctx) = self.registry.get_mut(id) {
            sync_window_context_frame_pacing(ctx, state, event_now);
        }
        // 在托盘事件与窗口命令同步完成后重新求值挂起态，确保托盘唤醒或延迟显隐立即触发出帧。
        let (pending_reveal, pending_hide) = self.registry.get(id).map_or((false, false), |ctx| {
            (
                ctx.deferred_reveal.is_pending(),
                ctx.deferred_hide.is_pending(),
            )
        });
        if pending_reveal || pending_hide {
            state.pacer.request_immediate(event_now);
            window.request_redraw();
        } else if dirty && !state.pacer.is_suspended() {
            state.pacer.note_dirty();
        }
        Flow::Continue
    }

    fn handle_window_frame(&mut self, state: &mut PlatformState, window: &NativeWindow) -> Flow {
        let id = platform_window_id(window);
        if let Some(&host_id) = self.devtools_window_to_target.get(&id) {
            state.pacer.set_animating(false);
            let Some(host_ctx) = self.registry.get_mut(host_id) else {
                self.sync_devtools_coordination();
                return Flow::Continue;
            };
            if !host_ctx.runtime.devtools_wants_undocked_window() {
                self.sync_devtools_coordination();
                return Flow::Continue;
            }
            let target_title = host_ctx.config.title.clone();
            let theme_lut =
                unbound_theme::ThemeLut::from_palette(&host_ctx.runtime.active_palette());
            if let Some(mut surf) = self.devtools_windows.remove(&host_id) {
                surf.set_title(window, &target_title);
                if surf.dirty {
                    let vp = surf.viewport();
                    let scale = surf.scale();
                    let mut frame = {
                        let (text_engine, glyph_cache, icon_atlas) = surf.render_caches_mut();
                        host_ctx.runtime.render_undocked_devtools_frame_with_icons(
                            vp,
                            scale,
                            text_engine,
                            glyph_cache,
                            icon_atlas,
                        )
                    };
                    let has_dual_slots =
                        frame.preview_slots[0].is_some() || frame.preview_slots[1].is_some();
                    if has_dual_slots {
                        let targets = host_ctx.renderer.as_mut().map_or([None, None], |r| {
                            host_ctx
                                .runtime
                                .resolve_undocked_preview_slots(r, &frame.preview_slots)
                        });
                        let bound_slots = surf.sync_preview_slot_bindings(targets);
                        for slot_idx in 0..2 {
                            if let Some(prim_idx) = frame.preview_primitive_indices[slot_idx] {
                                if let Some(slot) = bound_slots[slot_idx] {
                                    if let Some(prim) = frame.primitives.get_mut(prim_idx) {
                                        prim.border_token_or_tex = slot;
                                    }
                                } else if let Some(prim) = frame.primitives.get_mut(prim_idx) {
                                    prim.size = [0.0; 2];
                                }
                            }
                        }
                    } else {
                        let target = host_ctx.renderer.as_ref().and_then(|r| {
                            host_ctx
                                .runtime
                                .resolve_undocked_vram_preview(r, frame.vram_preview_binding)
                        });
                        let bound_slot = surf.sync_vram_preview_binding(target);
                        if let Some(prim_idx) = frame.vram_preview_primitive_index {
                            if let Some(slot) = bound_slot {
                                if let Some(prim) = frame.primitives.get_mut(prim_idx) {
                                    prim.border_token_or_tex = slot;
                                }
                            } else if let Some(prim) = frame.primitives.get_mut(prim_idx) {
                                prim.size = [0.0; 2];
                            }
                        }
                    }
                    if let Err(err) = surf.render(&frame, &theme_lut) {
                        eprintln!("[unbound-app] {err}");
                    }
                    surf.sync_ime(window, host_ctx.runtime.is_devtools_undocked_ime_allowed());
                    let area = host_ctx.runtime.devtools_undocked_ime_cursor_area(scale);
                    surf.sync_ime_cursor_area(window, area);
                }
                self.devtools_windows.insert(host_id, surf);
            }
            return Flow::Continue;
        }
        if self.tray_menu_host.is_prewarmed_window(id) {
            state.pacer.set_animating(false);
            if !self.tray_menu_host.is_open() {
                if self.tray_menu_shown {
                    self.hide_tray_menu_window(state, window);
                }
                return Flow::Continue;
            }
            if let Some(popup_rect) = self.tray_menu_host.active_popup_rect() {
                let needs_geometry_or_show =
                    !self.tray_menu_shown || self.tray_menu_last_rect != Some(popup_rect);
                if needs_geometry_or_show {
                    window.set_outer_position(popup_rect.x, popup_rect.y);
                    window.set_inner_size(popup_rect.width, popup_rect.height);
                }
                if self.tray_menu_dirty || needs_geometry_or_show {
                    self.tray_menu_dirty = false;
                    match self.render_active_tray_menu_surface() {
                        Ok(is_dark) => window.set_dark_mode(is_dark),
                        Err(_) => {
                            self.tray_menu_host.dismiss();
                            self.hide_tray_menu_window(state, window);
                            return Flow::Continue;
                        }
                    }
                }
                if needs_geometry_or_show {
                    window.set_visible(true);
                    window.activate_foreground();
                    state.visible = true;
                    state.occluded = false;
                    state.minimized = false;
                    state.pacer.set_visible(true);
                    state.pacer.set_occluded(false);
                    state.pacer.set_minimized(false);
                    self.tray_menu_shown = true;
                    self.tray_menu_last_rect = Some(popup_rect);
                }
            }
            return Flow::Continue;
        }
        let (_, tray_flow) = self.drain_tray_and_sync_residency(id, state, window);
        if tray_flow == Flow::Exit {
            return Flow::Exit;
        }
        if self.poll_deferred_hide_timeout(id, Instant::now(), state, window) {
            if self.should_exit_windowless_now() {
                return self.prepare_app_exit_live();
            }
            return Flow::Continue;
        }
        // 0-FPS 挂起态（隐藏到托盘/最小化/遮挡）收到后台异步唤醒（如全局热键、单实例 IPC 激活）时，
        // 必须在节流跳过之前先排空 `poll_async()` 并执行由此产生的窗口命令（如 `SetVisible(true)` / `ActivateForeground`），
        // 避免 `AppEvent::Custom` 滞留于通道而无法恢复窗口。
        let should_pre_drain_async = self.registry.get(id).is_some_and(|ctx| {
            state.pacer.is_suspended() || !ctx.residency.is_visible() || window.is_minimized()
        });
        if should_pre_drain_async {
            let _ = self
                .registry
                .get_mut(id)
                .map(|ctx| ctx.runtime.poll_async());
            let (cmd_flow, _) = self.drain_window_commands_live_with_outcome(id, state, window);
            if cmd_flow == Flow::Exit {
                return Flow::Exit;
            }
            if self.should_exit_windowless_now() {
                return self.prepare_app_exit_live();
            }
        }
        let needs_reattach = self
            .registry
            .get(id)
            .is_some_and(|ctx| ctx.renderer.is_none());
        if needs_reattach {
            if let Err(err) = self.reattach_window_gpu_resources(state, window) {
                eprintln!("[unbound-app] Multi-window GPU reattach failed on {id:?}: {err}");
                if self.gpu_recovery_breaker.record_failure(Instant::now()) {
                    let failures = self.gpu_recovery_breaker.consecutive_failures();
                    let _ = crate::crash::report_runtime_fault(
                        crate::crash::RuntimeFaultKind::GpuDeviceLostCircuitBreaker {
                            consecutive_failures: failures,
                        },
                        format!(
                            "Shared GPU reattach failed after {failures} consecutive attempts."
                        ),
                        err,
                    );
                    return self.prepare_app_exit_live();
                }
                self.flush_deferred_reveal_fallback(id, state, window);
                if self.flush_deferred_hide_fallback(id, state, window)
                    && self.should_exit_windowless_now()
                {
                    return self.prepare_app_exit_live();
                }
                return Flow::Continue;
            }
        }
        #[cfg(feature = "control-plane")]
        self.drain_control_window(id);
        let needs_drag_proxy_snapshot_bind = self.registry.get(id).is_some_and(|ctx| {
            ctx.config.ghost_purpose == Some(GhostPurpose::DragProxy)
                && ctx.renderer.is_some()
                && ctx.drag_proxy_bound_snapshot.is_none()
                && (self.active_drag_proxy_shared_snapshot.is_some()
                    || ctx
                        .runtime
                        .drag_proxy_content()
                        .is_some_and(|c| c.preview_shared_snapshot.is_some()))
        });
        if needs_drag_proxy_snapshot_bind {
            self.push_drag_proxy_content_to_window(id);
        }
        let Some(ctx) = self.registry.get_mut(id) else {
            return Flow::Continue;
        };
        ctx.flush_pending_to_platform_pacer(&mut state.pacer, Instant::now());
        let is_minimized = window.is_minimized();
        if ctx.should_skip_frame_for_throttle_with_pacer(&state.pacer) || is_minimized {
            let shield_unpresentable = is_minimized
                && (ctx.content_shield.requires_cloak_before_reveal()
                    || ctx.deferred_reveal.is_cloak_before_reveal());
            if is_minimized {
                state.pacer.set_minimized(true);
                ctx.sync_mirror_from_platform_pacer(&state.pacer);
            }
            state.pacer.set_animating(false);
            if !shield_unpresentable {
                self.flush_deferred_reveal_fallback(id, state, window);
            }
            if self.flush_deferred_hide_fallback(id, state, window)
                && self.should_exit_windowless_now()
            {
                return self.prepare_app_exit_live();
            }
            return Flow::Continue;
        }
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            let shield_unpresentable = ctx.content_shield.requires_cloak_before_reveal()
                || ctx.deferred_reveal.is_cloak_before_reveal();
            state.pacer.set_animating(false);
            if !shield_unpresentable {
                self.flush_deferred_reveal_fallback(id, state, window);
            }
            if self.flush_deferred_hide_fallback(id, state, window)
                && self.should_exit_windowless_now()
            {
                return self.prepare_app_exit_live();
            }
            return Flow::Continue;
        }
        let (width, height) = (size.width.max(1), size.height.max(1));
        let os_scale = ctx.sync_os_scale(window);
        let client_screen = window.client_rect_on_screen();
        let (outer_x, outer_y) = window
            .outer_position()
            .unwrap_or((client_screen.x, client_screen.y));
        ctx.screen_origin = (client_screen.x, client_screen.y);
        ctx.set_outer_bounds(ScreenRect::new(
            outer_x,
            outer_y,
            client_screen.width.max(width).max(1),
            client_screen.height.max(height).max(1),
        ));
        ctx.runtime
            .set_window_screen_origin((client_screen.x, client_screen.y), id);
        let now = Instant::now();
        let raw_dt = now.saturating_duration_since(ctx.last_frame).as_secs_f32();
        let dt = resolve_frame_anim_dt(raw_dt, state.pacer.animating());
        ctx.last_frame = now;

        sync_window_context_frame_pacing(ctx, state, now);
        let settled = state.poll_resize(now);
        let mut swapchain_recreated_this_frame = false;
        if ctx.swapchain_dirty || settled.is_some() || ctx.committed_request != (width, height) {
            if let (Some(renderer), Some(swapchain), Some(surface)) =
                (&mut ctx.renderer, &mut ctx.swapchain, &ctx.surface)
            {
                let composite_alpha =
                    resolve_composite_alpha(ctx.surface_alpha, surface, &renderer.gpu);
                let sync_mode = state.pacer.pacing_config().present_sync_mode;
                let present = build_present_config(
                    &renderer.gpu.enabled_device_extensions,
                    sync_mode,
                    composite_alpha,
                    window.resize_anchor(),
                );
                if let Err(error) =
                    swapchain.recreate(&renderer.gpu, surface, width, height, &present)
                {
                    eprintln!("[unbound-app] Could not recreate swapchain: {error:?}");
                    ctx.swapchain_dirty = true;
                    self.flush_deferred_reveal_fallback(id, state, window);
                    if self.flush_deferred_hide_fallback(id, state, window)
                        && self.should_exit_windowless_now()
                    {
                        return self.prepare_app_exit_live();
                    }
                    return Flow::Continue;
                }
                swapchain_recreated_this_frame = true;
                let actual_mode = Some(swapchain.present_mode());
                state.pacer.set_actual_present_mode(actual_mode);
                ctx.runtime.set_premultiplied_surface(
                    composite_alpha == CompositeAlphaMode::PreMultiplied,
                );
                let (actual_w, actual_h) = swapchain.extent();
                if should_retry_swapchain_after_recreate((width, height), (actual_w, actual_h)) {
                    ctx.swapchain_dirty = true;
                    state.pacer.request_immediate(now);
                    window.request_redraw();
                    if actual_w == 0 || actual_h == 0 {
                        self.flush_deferred_reveal_fallback(id, state, window);
                        if self.flush_deferred_hide_fallback(id, state, window)
                            && self.should_exit_windowless_now()
                        {
                            return self.prepare_app_exit_live();
                        }
                        return Flow::Continue;
                    }
                } else {
                    ctx.committed_request = (width, height);
                    ctx.swapchain_dirty = false;
                }
                let _ = ctx.runtime.render_captures_mut().on_surface_resized();
                renderer.set_capture_epoch(ctx.runtime.render_captures().epoch());
                let _ = renderer.ensure_depth_size(actual_w, actual_h);
            }
        }

        let (chain_w, chain_h) = ctx
            .swapchain
            .as_ref()
            .map_or((width, height), Swapchain::extent);
        ctx.runtime.sync_physical_viewport(
            Vec2::new(chain_w.max(1) as f32, chain_h.max(1) as f32),
            os_scale,
        );
        let maximized = window.is_maximized()
            || (ctx.deferred_show_on_first_frame
                && ctx.config.initial_maximized
                && !ctx.config.floating_policy.no_activate);
        ctx.runtime.context_mut().window_maximized = maximized;
        if let Some(native_normal) = window.normal_bounds() {
            ctx.set_normal_bounds(Some(native_normal));
        } else if !maximized {
            ctx.set_normal_bounds(Some(ctx.outer_bounds));
        }
        let prev_dock_accepts = ctx.runtime.runtime_accepts_dock_drop();
        ctx.runtime.context_mut().window_always_on_top = window.is_always_on_top();
        ctx.runtime.context_mut().window_fullscreen = window.is_fullscreen();
        let dock_accepts_changed = ctx.runtime.runtime_accepts_dock_drop() != prev_dock_accepts;
        ctx.runtime
            .sync_supports_global_window_positioning(window.supports_global_window_positioning());

        let before_render_dirty = Self::invoke_before_render(
            &mut self.on_before_render,
            &mut self.on_before_render_context,
            id,
            ctx,
        );

        let mut should_exit_after_first_present = false;
        if !ctx.first_frame_presented {
            if let Some(handle) = self.preloaded_font_db.take() {
                let _ = handle.join();
            }
            self.startup_trace
                .mark(crate::startup_trace::StartupMilestone::TextReady);
        }
        let skip_underlying_frame = ctx
            .splash
            .as_ref()
            .is_some_and(crate::splash::SplashController::should_skip_underlying_frame);
        let mut report = if skip_underlying_frame {
            crate::FrameReport::empty()
        } else {
            let _ = ctx.runtime.tick_with_clock(dt, raw_dt);
            ctx.runtime.frame(0.0)
        };
        if !ctx.first_frame_presented {
            self.startup_trace
                .mark(crate::startup_trace::StartupMilestone::FirstFrameCpu);
        }
        let now_secs = self.theme_clock_epoch.elapsed().as_secs_f64();
        let trigger_secs = {
            let app_ctx = ctx.runtime.context();
            let sys_accent = app_ctx.resolved_system_accent();
            let sys_bits =
                sys_accent.map(|c| [c.r.to_bits(), c.g.to_bits(), c.b.to_bits(), c.a.to_bits()]);
            let key = (app_ctx.theme, app_ctx.preset, app_ctx.accent, sys_bits);
            match self.shared_theme_trigger {
                Some((prev_key, ts)) if prev_key == key => ts,
                _ => {
                    self.shared_theme_trigger = Some((key, now_secs));
                    now_secs
                }
            }
        };
        sync_window_context_frame_pacing(ctx, state, Instant::now());
        let theme_changed = ctx.sync_theme_at(window, now_secs, trigger_secs);
        ctx.sync_appearance(window);
        if dock_accepts_changed {
            self.geometries_dirty = true;
        }
        self.sync_open_tray_menu_appearance(id, theme_changed);
        let Some(ctx) = self.registry.get_mut(id) else {
            return Flow::Continue;
        };

        let frame_number = ctx.runtime.frame_count();
        let mut device_lost_origin: Option<DeviceLostOrigin> = None;
        let mut wait_failed = false;
        if let Some(renderer) = &mut ctx.renderer {
            if let Err(error) = renderer.wait_for_previous_frame() {
                ctx.frame_dropped = true;
                wait_failed = true;
                if is_device_lost(&error) {
                    log::error!(
                        "[unbound-app] Waiting for previous frame failed with DeviceLost on {id:?} (frame={frame_number}): {error:?}"
                    );
                    device_lost_origin = Some(DeviceLostOrigin {
                        stage: DeviceLostStage::WaitForPreviousFrame,
                        window_id: id,
                        frame: frame_number,
                    });
                } else {
                    log::warn!(
                        "[unbound-app] Waiting for previous frame failed on {id:?} (frame={frame_number}): {error:?}"
                    );
                }
            }
        }
        if let Some(origin) = device_lost_origin {
            if self.gpu_recovery_breaker.record_failure(Instant::now()) {
                let failures = self.gpu_recovery_breaker.consecutive_failures();
                let _ = crate::crash::report_runtime_fault(
                    crate::crash::RuntimeFaultKind::GpuDeviceLostCircuitBreaker {
                        consecutive_failures: failures,
                    },
                    format!(
                        "Shared GPU device lost {failures} consecutive times; halting recovery."
                    ),
                    origin.fault_detail("VK_ERROR_DEVICE_LOST"),
                );
                return self.prepare_app_exit_live();
            }
            match self.recover_shared_gpu(state, window, origin) {
                Ok(()) => {}
                Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker { summary, detail }) => {
                    log::error!("[unbound-app] {summary} ({detail})");
                    let failures = self.gpu_recovery_breaker.consecutive_failures().max(1);
                    let _ = crate::crash::report_runtime_fault(
                        crate::crash::RuntimeFaultKind::GpuDeviceLostCircuitBreaker {
                            consecutive_failures: failures,
                        },
                        summary,
                        detail,
                    );
                    return self.prepare_app_exit_live();
                }
                Err(SharedGpuRecoveryError::RecoverableFailed(err)) => {
                    log::error!("[unbound-app] Shared GPU recovery failed: {err}");
                    if self.gpu_recovery_breaker.record_failure(Instant::now()) {
                        let failures = self.gpu_recovery_breaker.consecutive_failures();
                        let _ = crate::crash::report_runtime_fault(
                            crate::crash::RuntimeFaultKind::GpuDeviceLostCircuitBreaker {
                                consecutive_failures: failures,
                            },
                            format!("Shared GPU recovery failed after {failures} attempts."),
                            err,
                        );
                        return self.prepare_app_exit_live();
                    }
                }
            }
            self.flush_deferred_reveal_fallback(id, state, window);
            let _ = self.flush_deferred_hide_fallback(id, state, window);
            return Flow::Continue;
        }
        if wait_failed {
            if !report.atlas_uploads.is_empty() {
                // 本帧已被 frame() 排空的字形/图标图集上传未能提交至 GPU，
                // 立即失效图集缓存并请求全量重建与重绘，避免文字或图标永久缺失。
                ctx.runtime.clear_icon_atlas();
                ctx.runtime.request_full_rebuild();
                window.request_redraw();
            }
            self.flush_deferred_reveal_fallback(id, state, window);
            if self.flush_deferred_hide_fallback(id, state, window)
                && self.should_exit_windowless_now()
            {
                return self.prepare_app_exit_live();
            }
            return Flow::Continue;
        }

        let had_video_activity = !report.video_surface_ops.is_empty()
            || ctx
                .runtime
                .asset_hub()
                .video_surface_metrics()
                .active_surfaces
                > 0;
        let has_gpu_resource_ops = !report.external_texture_ops.is_empty()
            || !report.video_surface_ops.is_empty()
            || !report.bc7_ops.is_empty()
            || !report.tile_atlas_ops.is_empty()
            || !report.custom_viewports.is_empty()
            || ctx
                .renderer
                .as_ref()
                .is_some_and(unbound_gpu::Renderer::has_retired_vram_resources);
        if has_gpu_resource_ops
            && let Some(surf) = self.devtools_windows.get_mut(&id)
            && surf.bound_preview_target().is_some()
        {
            surf.wait_all_in_flight_and_unbind_preview();
            surf.mark_dirty();
        }
        if ctx.process_external_texture_ops(report.external_texture_ops, window) {
            ctx.frame_dropped = true;
            device_lost_origin = Some(DeviceLostOrigin {
                stage: DeviceLostStage::ExternalTextureOps,
                window_id: id,
                frame: frame_number,
            });
        }
        if device_lost_origin.is_none()
            && ctx.process_managed_external_texture_ops(report.managed_external_texture_ops, window)
        {
            ctx.frame_dropped = true;
            device_lost_origin = Some(DeviceLostOrigin {
                stage: DeviceLostStage::ManagedExternalTextureOps,
                window_id: id,
                frame: frame_number,
            });
        }
        if device_lost_origin.is_none()
            && ctx.process_video_surface_ops(
                report.video_surface_ops,
                &mut report.texture_blurs,
                window,
            )
        {
            ctx.frame_dropped = true;
            device_lost_origin = Some(DeviceLostOrigin {
                stage: DeviceLostStage::VideoSurfaceOps,
                window_id: id,
                frame: frame_number,
            });
        }
        let blur_backfilled = if device_lost_origin.is_none() {
            let backfilled = ctx.process_texture_blurs(&report.texture_blurs, window);
            if ctx.sync_custom_viewports(&report.custom_viewports, window) {
                ctx.frame_dropped = true;
                device_lost_origin = Some(DeviceLostOrigin {
                    stage: DeviceLostStage::SyncCustomViewports,
                    window_id: id,
                    frame: frame_number,
                });
            }
            if device_lost_origin.is_none() {
                ctx.process_bc7_ops(report.bc7_ops, window);
                ctx.process_tile_atlas_ops(report.tile_atlas_ops, window);
            }
            backfilled
        } else {
            false
        };

        let mut revealed_deferred_window = false;
        let mut should_focus_revealed = false;
        let mut frame_presented = false;
        let mut splash_keep_animating = false;
        if device_lost_origin.is_none() && !report.atlas_uploads.is_empty() {
            let upload_result = ctx.renderer.as_ref().and_then(|renderer| {
                renderer
                    .atlases()
                    .map(|atlases| atlases.upload_batch(&renderer.gpu, &report.atlas_uploads))
            });
            match upload_result {
                Some(Ok(())) => {}
                Some(Err(error)) => {
                    ctx.frame_dropped = true;
                    if is_device_lost(&error) {
                        log::error!(
                            "[unbound-app] Could not upload window atlas glyphs (DeviceLost on {id:?}, frame={frame_number}): {error:?}"
                        );
                        device_lost_origin = Some(DeviceLostOrigin {
                            stage: DeviceLostStage::AtlasUploads,
                            window_id: id,
                            frame: frame_number,
                        });
                    } else {
                        log::warn!(
                            "[unbound-app] Could not upload window atlas glyphs on {id:?} (frame={frame_number}): {error:?}"
                        );
                        // 非 DeviceLost 的图集上传失败后清空图集缓存并请求全量重建，避免静默丢失排空的字形/图标。
                        ctx.runtime.clear_icon_atlas();
                        ctx.runtime.request_full_rebuild();
                        window.request_redraw();
                    }
                }
                None => {
                    ctx.frame_dropped = true;
                    ctx.runtime.clear_icon_atlas();
                    ctx.runtime.request_full_rebuild();
                    window.request_redraw();
                }
            }
        }
        if device_lost_origin.is_none()
            && let Some(renderer) = ctx.renderer.as_mut()
        {
            ctx.runtime
                .maintain_snapshot_cache_pool_before_present(renderer);
        }
        let mut committed_snapshot_key: Option<crate::SnapshotCacheKey> = None;
        if state.take_surface_exposed() {
            ctx.frame_dropped = true;
        }
        let lm_policy_pre = ctx.runtime.ctx.motion_policy();
        let has_active_live_motion = crate::core_types::is_live_motion_actively_rendering(
            ctx.runtime.ctx.background_settings().mode,
            lm_policy_pre.reduced_motion,
            lm_policy_pre.effective_enabled(unbound_anim::MotionCategory::Decorative),
            state.minimized,
            ctx.residency.is_visible() && !ctx.was_suspended,
        );
        let short_circuit_present =
            crate::should_short_circuit_identical_present(crate::PresentShortCircuitInput {
                diff_identical: matches!(report.diff, unbound_widgets::diff::SceneDiff::Identical),
                first_frame_presented: ctx.first_frame_presented,
                swapchain_recreated_or_dirty: swapchain_recreated_this_frame || ctx.swapchain_dirty,
                frame_dropped: ctx.frame_dropped,
                aux_changed: report.aux_changed,
                theme_changed,
                blur_backfilled,
                has_gpu_resource_or_atlas_ops: has_gpu_resource_ops
                    || !report.atlas_uploads.is_empty(),
                has_pending_window_transition_or_splash: ctx.deferred_reveal.is_pending()
                    || ctx.deferred_hide.is_pending()
                    || ctx.content_shield.requires_high_priority_redraw()
                    || ctx.splash.is_some(),
                has_pending_render_capture: ctx.runtime.render_captures().is_armed()
                    || ctx.runtime.has_pending_post_frame_roi_capture_work(),
                has_active_live_motion,
            });
        if !short_circuit_present
            && let Some(renderer) = device_lost_origin
                .is_none()
                .then_some(())
                .and(ctx.renderer.as_mut())
        {
            if let Some(swapchain) = &mut ctx.swapchain {
                match swapchain.acquire_outcome(1_000_000_000) {
                    Ok(AcquireOutcome::Ready { image, suboptimal }) => {
                        if suboptimal {
                            ctx.swapchain_dirty = true;
                            window.request_redraw();
                        }
                        if ctx.scene_generation == 0
                            || report.diff.bumps_generation()
                            || ctx.frame_dropped
                            || blur_backfilled
                        {
                            ctx.scene_generation = ctx.scene_generation.wrapping_add(1).max(1);
                        }
                        let dirty_ranges = if ctx.frame_dropped || blur_backfilled {
                            &[][..]
                        } else {
                            report.diff.ranges()
                        };
                        let (actual_w, actual_h) = swapchain.extent();
                        let effective_scale = ctx.runtime.context().effective_scale();
                        let camera =
                            Camera::ui((actual_w as f32, actual_h as f32), effective_scale);
                        let active_theme = ctx.runtime.context().theme;
                        let active_palette = ctx.runtime.active_palette();
                        let backdrops = crate::collect_backdrops_for_theme(
                            &report.backdrops,
                            effective_scale,
                            active_theme,
                            &active_palette,
                            ctx.runtime.context().transparency_enabled,
                        );
                        let canvas_camera = ctx.runtime.resolved_canvas_gpu_camera();
                        let splash_overlay = if let Some(splash_ctrl) = ctx.splash.as_mut() {
                            if splash_ctrl.is_active() {
                                if ctx.splash_icon_light_slot.is_none() {
                                    if let Some(frame) = ctx
                                        .app_icon
                                        .as_ref()
                                        .and_then(|icon| icon.best_frame_for_theme(256, false))
                                    {
                                        let desc = unbound_gpu::ManagedExternalTextureDesc::new(
                                            frame.width,
                                            frame.height,
                                            true,
                                        );
                                        if let Ok(slot) =
                                            renderer.upload_external_rgba8(desc, &frame.rgba)
                                        {
                                            ctx.splash_icon_light_slot = Some(slot);
                                        }
                                    }
                                }
                                if ctx.splash_icon_dark_slot.is_none()
                                    && ctx
                                        .app_icon
                                        .as_ref()
                                        .is_some_and(crate::icon::AppIcon::has_dark_variant)
                                {
                                    if let Some(frame) = ctx
                                        .app_icon
                                        .as_ref()
                                        .and_then(|icon| icon.best_frame_for_theme(256, true))
                                    {
                                        let desc = unbound_gpu::ManagedExternalTextureDesc::new(
                                            frame.width,
                                            frame.height,
                                            true,
                                        );
                                        if let Ok(slot) =
                                            renderer.upload_external_rgba8(desc, &frame.rgba)
                                        {
                                            ctx.splash_icon_dark_slot = Some(slot);
                                        }
                                    }
                                }
                                let can_dismiss =
                                    ctx.first_frame_presented || !ctx.deferred_show_on_first_frame;
                                let handle_ready = can_dismiss
                                    && ctx
                                        .startup_handle
                                        .as_ref()
                                        .is_none_or(crate::splash::StartupHandle::is_ready);
                                if can_dismiss {
                                    let _ = splash_ctrl.tick(now, handle_ready, false);
                                }
                                if splash_ctrl.is_active() {
                                    splash_keep_animating = true;
                                    let is_dark =
                                        crate::window_host_core::is_dark_window_icon_theme(
                                            active_theme,
                                        );
                                    let icon_slot = if is_dark {
                                        ctx.splash_icon_dark_slot.or(ctx.splash_icon_light_slot)
                                    } else {
                                        ctx.splash_icon_light_slot
                                    };
                                    let opacity = splash_ctrl.opacity(now);
                                    let backdrop_active =
                                        ctx.appearance.applied_clear_alpha() < 0.999;
                                    let vp_logical = Vec2::new(
                                        actual_w as f32 / effective_scale.max(0.5),
                                        actual_h as f32 / effective_scale.max(0.5),
                                    );
                                    let phase = splash_ctrl.phase();
                                    Some((
                                        crate::splash::compose_splash_phase_overlay(
                                            &ctx.runtime.scene().primitives,
                                            &ctx.runtime.scene().transforms,
                                            &ctx.runtime.scene().clips,
                                            &ctx.runtime.scene().payloads,
                                            vp_logical,
                                            backdrop_active,
                                            splash_ctrl.config(),
                                            phase,
                                            opacity,
                                            icon_slot,
                                        ),
                                        phase,
                                        ctx.scene_generation.wrapping_add(1).max(1),
                                    ))
                                } else {
                                    ctx.scene_generation =
                                        ctx.scene_generation.wrapping_add(1).max(1);
                                    None
                                }
                            } else {
                                None
                            }
                        } else {
                            None
                        };

                        if renderer.has_retired_vram_resources() {
                            if ctx.runtime.has_active_vram_readback() {
                                ctx.runtime
                                    .flush_active_vram_readback_before_reclaim(renderer);
                            }
                            if let Some(surf) = self.devtools_windows.get_mut(&id)
                                && surf.has_any_bound_preview()
                            {
                                surf.wait_all_in_flight_and_unbind_preview();
                                surf.mark_dirty();
                            }
                        }
                        if ctx.runtime.render_captures().has_pending_gpu_destroy() {
                            let _ = renderer.wait_all_in_flight_and_unbind_preview();
                            ctx.runtime.clear_bound_frame_preview_slots();
                            if let Some(surf) = self.devtools_windows.get_mut(&id) {
                                surf.wait_all_in_flight_and_unbind_preview();
                                surf.mark_dirty();
                            }
                            let gpu = renderer.shared_gpu();
                            let _ = ctx
                                .runtime
                                .render_captures_mut()
                                .flush_pending_gpu_destroy(&gpu);
                        }
                        ctx.runtime.prepare_docked_vram_preview(renderer);
                        let _ = ctx.runtime.prepare_docked_preview_slots(renderer);
                        let _ = ctx.runtime.poll_pending_frame_pixel_history(renderer);
                        let _ = ctx.runtime.poll_pending_frame_export(renderer);
                        let _ = ctx.runtime.poll_pending_clipboard_screenshot(renderer);
                        renderer
                            .set_live_diagnostic_mode(ctx.runtime.desired_live_diagnostic_mode());
                        let render_started = Instant::now();
                        let perf_active = ctx.runtime.is_performance_monitor_active();
                        let host_primitive_count = ctx.runtime.host_primitive_count();
                        let host_backdrop_count = ctx.runtime.host_backdrop_count();
                        let host_offset = ctx.runtime.last_host_offset();
                        let content_vp = ctx.runtime.devtools_content_viewport();
                        let host_extent = crate::render_capture_store::compute_host_capture_extent(
                            swapchain.extent(),
                            (content_vp.size.x, content_vp.size.y),
                            ctx.runtime.ctx.effective_scale(),
                        );
                        let capture_armed = ctx.runtime.render_captures().is_armed();
                        let capture_custom_viewports = if capture_armed {
                            crate::render_capture_store::snapshot_custom_viewports(
                                ctx.runtime.last_custom_viewports(),
                            )
                        } else {
                            Vec::new()
                        };
                        ctx.runtime.sync_renderer_exploded_view(renderer);
                        ctx.runtime.sync_renderer_compare_diff_params(renderer);
                        let splash_showing_only =
                            splash_overlay.as_ref().is_some_and(|(_, phase, _)| {
                                matches!(phase, crate::splash::SplashPhase::Showing)
                            });
                        let pending_roi_ticket = if splash_showing_only {
                            None
                        } else {
                            ctx.runtime.prepare_post_frame_roi_capture(renderer)
                        };
                        // 在借用 scene_data 前计算实时动效 48B Push Constants 并按需保活连续帧节拍。
                        let lm_pc = if splash_overlay.is_some() {
                            None
                        } else {
                            let (lm_w, lm_h) = swapchain.extent();
                            let lm_visible = ctx.residency.is_visible() && !ctx.was_suspended;
                            let lm_elapsed = ctx.live_motion_epoch.elapsed().as_secs_f64();
                            let lm_policy = ctx.runtime.ctx.motion_policy();
                            let lm_anim_decorative = lm_policy
                                .effective_enabled(unbound_anim::MotionCategory::Decorative);
                            let lm_accent = ctx
                                .runtime
                                .ctx
                                .system_accent
                                .or(ctx
                                    .runtime
                                    .ctx
                                    .follow_system_accent
                                    .then_some(ctx.runtime.ctx.os_system_accent)
                                    .flatten())
                                .unwrap_or_else(|| {
                                    if ctx.runtime.ctx.theme == unbound_theme::ThemeKind::Light {
                                        ctx.runtime.ctx.accent.light_ramp().0
                                    } else {
                                        ctx.runtime.ctx.accent.dark_ramp().0
                                    }
                                });
                            let pc = crate::window_runner::compute_live_motion_push_constants(
                                &mut ctx.live_motion_clock,
                                ctx.runtime.ctx.background_settings(),
                                ctx.runtime.ctx.theme,
                                lm_accent,
                                [lm_w as f32, lm_h as f32],
                                lm_elapsed,
                                lm_visible,
                                ctx.runtime.window_active(),
                                lm_policy.reduced_motion,
                                lm_anim_decorative,
                            );
                            if pc.is_some()
                                && unbound_widgets::LiveMotionFrameSchedule::next_step_delay(
                                    lm_policy.reduced_motion,
                                    lm_anim_decorative,
                                    !lm_visible,
                                )
                                .is_some()
                            {
                                ctx.runtime.ctx.request_animation_frame();
                                ctx.runtime
                                    .request_animation_demand(crate::AnimationDemand::Continuous);
                            }
                            pc
                        };
                        let (scene_data, render_captures) =
                            ctx.runtime.scene_and_render_captures_mut();
                        let capture_node_spans = if capture_armed {
                            crate::render_capture_store::snapshot_node_spans(
                                &scene_data.node_spans,
                                host_primitive_count.min(scene_data.primitives.len()),
                            )
                        } else {
                            Vec::new()
                        };
                        let render_result = if let Some((
                            (s_prims, s_transforms, s_clips, s_payloads),
                            s_phase,
                            s_gen,
                        )) = splash_overlay
                        {
                            ctx.scene_generation = s_gen;
                            let showing_only =
                                matches!(s_phase, crate::splash::SplashPhase::Showing);
                            let splash_backdrops = if showing_only {
                                &[][..]
                            } else {
                                &backdrops[..]
                            };
                            let splash_scene = unbound_gpu::SceneUpload {
                                primitives: &s_prims,
                                transforms: &s_transforms,
                                clips: &s_clips,
                                payloads: &s_payloads,
                                generation: s_gen,
                                camera,
                                key_prefix: 0,
                                dirty_ranges: &[],
                                aux_changed: true,
                                backdrops: splash_backdrops,
                                canvas_camera,
                                canvas_primitive_count: if showing_only {
                                    0
                                } else {
                                    scene_data.canvas_primitive_count
                                },
                            };
                            if showing_only {
                                renderer.clear_inspector_params();
                                renderer.clear_compare_diff_params();
                                renderer.set_exploded_view(None);
                            } else {
                                crate::sync_scene_inspector_params(renderer, scene_data);
                            }
                            let _ = renderer.set_timing_enabled(perf_active);
                            renderer.set_clear_alpha(ctx.appearance.applied_clear_alpha());
                            renderer.set_live_motion(None);
                            renderer.render_into_swapchain_ring(
                                &splash_scene,
                                swapchain,
                                &image,
                                None,
                            )
                        } else {
                            let scene = crate::scene_upload_with_canvas_camera(
                                scene_data,
                                &backdrops,
                                camera,
                                canvas_camera,
                                ctx.scene_generation,
                                dirty_ranges,
                                report.aux_changed,
                            );
                            crate::sync_scene_inspector_params(renderer, scene_data);
                            let _ = renderer.set_timing_enabled(perf_active);
                            renderer.set_clear_alpha(ctx.appearance.applied_clear_alpha());
                            renderer.set_live_motion(lm_pc);
                            let frame_damage =
                                if ctx.frame_dropped || blur_backfilled || lm_pc.is_some() {
                                    None
                                } else {
                                    report.damage_rect
                                };
                            crate::render_capture_store::render_frame_with_capture_isolation(
                                render_captures,
                                renderer,
                                &scene,
                                swapchain,
                                &image,
                                frame_damage,
                                host_primitive_count,
                                host_backdrop_count,
                                [host_offset.x, host_offset.y],
                                host_extent,
                                capture_node_spans,
                                capture_custom_viewports,
                                render_started,
                            )
                        };
                        let mut present_damage = None;
                        let render_ok = match render_result {
                            Err(ref err) => {
                                ctx.frame_dropped = true;
                                if is_device_lost(err) {
                                    log::error!(
                                        "[unbound-app] Shared GPU device lost during render on {id:?} (frame={frame_number}): {err:?}"
                                    );
                                    device_lost_origin = Some(DeviceLostOrigin {
                                        stage: DeviceLostStage::Render,
                                        window_id: id,
                                        frame: frame_number,
                                    });
                                } else {
                                    log::warn!(
                                        "[unbound-app] multi-window render failed on {id:?}: {err:?}"
                                    );
                                    // 渲染提交前失败时 `image.render_finished` 未被置位，严禁调用 present，
                                    // 并标记交换链重建以回收已获取的图像与 `image.available` 信号量。
                                    ctx.swapchain_dirty = true;
                                }
                                false
                            }
                            Ok((_, dmg)) => {
                                if let Some(ticket) = pending_roi_ticket
                                    && let Some(roi_result) = renderer.take_post_frame_roi_capture()
                                    && matches!(
                                        ctx.runtime.finish_post_frame_roi_capture(
                                            ticket, roi_result, renderer,
                                        ),
                                        Some(
                                            crate::SnapshotInsertOutcome::Inserted { .. }
                                                | crate::SnapshotInsertOutcome::OverwrittenInPlace { .. }
                                        )
                                    )
                                {
                                    committed_snapshot_key = Some(ticket.key);
                                    if ctx
                                        .runtime
                                        .should_request_redraw_after_snapshot_commit(ticket.key)
                                    {
                                        let redraw_now = Instant::now();
                                        state.pacer.request_frame(redraw_now);
                                        window.request_redraw();
                                    }
                                } else if pending_roi_ticket.is_none() && ctx.runtime.dirty() != crate::DirtyFlags::NONE {
                                    let redraw_now = Instant::now();
                                    state.pacer.request_frame(redraw_now);
                                    window.request_redraw();
                                }
                                present_damage = dmg;
                                ctx.frame_dropped = false;
                                let render_ms = render_started.elapsed().as_secs_f32() * 1000.0;
                                let incremental_upload =
                                    !matches!(report.diff, unbound_widgets::diff::SceneDiff::Whole);
                                ctx.runtime.finish_gpu_frame_telemetry(
                                    renderer,
                                    swapchain.estimated_vram_bytes(),
                                    render_ms,
                                    incremental_upload,
                                );
                                state.pacer.record_active_frame_timing(
                                    render_ms,
                                    renderer.last_lightweight_gpu_timing(),
                                    renderer.timestamp_query_supported(),
                                );
                                if ctx
                                    .runtime
                                    .sync_vram_inspector(renderer, swapchain.vram_meta())
                                {
                                    window.request_redraw();
                                    if let Some(surf) = self.devtools_windows.get_mut(&id) {
                                        surf.mark_dirty();
                                    }
                                }
                                if ctx.runtime.has_active_vram_export() {
                                    window.request_redraw();
                                }
                                // 渲染提交已完成待上传批次录制与阶梯扩容，同步实际页尺寸回 IconAtlas。
                                if let Some(atlases) = renderer.atlases() {
                                    ctx.runtime.sync_icon_atlas_page_sizes(atlases);
                                }
                                true
                            }
                        };
                        if render_ok && device_lost_origin.is_none() {
                            let present_ok = match swapchain.present_outcome_with_damage(
                                &renderer.gpu,
                                image.index,
                                image.render_finished,
                                present_damage,
                            ) {
                                Ok(PresentOutcome::Optimal) => true,
                                Ok(PresentOutcome::Recreate) => {
                                    ctx.swapchain_dirty = true;
                                    state.resize.mark_out_of_date(unbound_platform::Extent::new(
                                        actual_w, actual_h,
                                    ));
                                    state.pacer.request_immediate(Instant::now());
                                    window.request_redraw();
                                    true
                                }
                                Err(ref err) => {
                                    if is_device_lost(err) {
                                        log::error!(
                                            "[unbound-app] Shared GPU device lost during present on {id:?} (frame={frame_number}): {err:?}"
                                        );
                                        ctx.frame_dropped = true;
                                        device_lost_origin = Some(DeviceLostOrigin {
                                            stage: DeviceLostStage::Present,
                                            window_id: id,
                                            frame: frame_number,
                                        });
                                    } else {
                                        ctx.swapchain_dirty = true;
                                    }
                                    false
                                }
                            };
                            if device_lost_origin.is_none() {
                                let was_first_present = present_ok && !ctx.first_frame_presented;
                                if present_ok {
                                    if ctx.deferred_show_on_first_frame
                                        && !ctx.first_frame_presented
                                    {
                                        let pending_reveal =
                                            ctx.deferred_reveal.on_frame_presented();
                                        ctx.first_frame_presented = true;
                                        ctx.deferred_show_on_first_frame = false;
                                        if ctx.config.initial_maximized
                                            && !ctx.config.floating_policy.no_activate
                                        {
                                            let normal_bounds = ctx
                                                .config
                                                .initial_normal_bounds
                                                .or_else(|| window.normal_bounds());
                                            window.set_maximized_with_bounds(true, normal_bounds);
                                            let post_size = window.inner_size();
                                            if (post_size.width, post_size.height)
                                                != (actual_w, actual_h)
                                            {
                                                ctx.swapchain_dirty = true;
                                            }
                                        } else if ctx.config.floating_policy.no_activate {
                                            window.set_visible_no_activate(true);
                                        } else {
                                            window.set_visible(true);
                                        }
                                        if pending_reveal.is_some_and(|a| a.activate_foreground)
                                            && !ctx.config.floating_policy.no_activate
                                        {
                                            window.activate_foreground();
                                        }
                                        ctx.residency.set_visible(true);
                                        state.visible = true;
                                        state.pacer.set_visible(true);
                                        ctx.sync_mirror_from_platform_pacer(&state.pacer);
                                        state.occlusion.set_visible(true);
                                        revealed_deferred_window = true;
                                        should_focus_revealed =
                                            !ctx.config.floating_policy.no_activate;
                                        if let Some(splash_ctrl) = ctx.splash.as_mut() {
                                            splash_ctrl.on_window_revealed(Instant::now());
                                        }
                                        // 首帧是在窗口隐藏态提交给交换链的；软光栅（如 Lavapipe GDI WSI）在显窗前
                                        // 写入的重定向位图不会被 DWM 保留，显窗后立即补绘一帧可见帧并提交表面。
                                        if cfg!(not(windows))
                                            || ctx
                                                .renderer
                                                .as_ref()
                                                .is_some_and(|r| r.gpu.is_software_rasterizer())
                                        {
                                            ctx.software_surface_committed = false;
                                            state.mark_surface_exposed();
                                            let reveal_now = Instant::now();
                                            state.pacer.request_immediate(reveal_now);
                                            window.request_redraw();
                                        }
                                    } else {
                                        ctx.first_frame_presented = true;
                                        frame_presented = true;
                                        if !ctx.software_surface_committed
                                            && ctx
                                                .renderer
                                                .as_ref()
                                                .is_some_and(|r| r.gpu.is_software_rasterizer())
                                            && window.is_visible() == Some(true)
                                        {
                                            let _ = window.commit_software_present_surface();
                                            ctx.software_surface_committed = true;
                                        }
                                    }
                                }
                                if was_first_present {
                                    self.startup_trace
                                        .mark(crate::startup_trace::StartupMilestone::FirstPresent);
                                    if !self.post_present_warmup_triggered
                                        && self.primary_host_capabilities.desktop_startup_warmup
                                        && !self.startup_trace.exit_after_first_present()
                                    {
                                        self.post_present_warmup_triggered = true;
                                        let _ = unbound_text::trigger_background_font_scan();
                                        if let Some(renderer) = ctx.renderer.as_ref() {
                                            let _ = renderer.spawn_tier1_warmup();
                                        }
                                    }
                                    self.startup_trace.mark(
                                        crate::startup_trace::StartupMilestone::InteractiveReady,
                                    );
                                    let _ = self.startup_trace.emit_to(&mut std::io::stderr());
                                    if self.startup_trace.exit_after_first_present() {
                                        should_exit_after_first_present = true;
                                    }
                                }
                                let presented_at = Instant::now();
                                state.pacer.on_present(presented_at);
                                ctx.runtime.context_mut().sync_frame_pacing_telemetry(
                                    state.pacer.telemetry(presented_at),
                                );
                                ctx.runtime
                                    .context_mut()
                                    .sync_frame_headroom(state.pacer.frame_headroom(presented_at));
                                self.gpu_recovery_breaker.record_healthy_frame();
                            }
                        }
                    }
                    Ok(AcquireOutcome::OutOfDate) => {
                        ctx.swapchain_dirty = true;
                        ctx.frame_dropped = true;
                        state
                            .resize
                            .mark_out_of_date(unbound_platform::Extent::new(width, height));
                        let retry_at = Instant::now();
                        state.pacer.request_immediate(retry_at);
                        window.request_redraw();
                    }
                    Err(ref err) if is_device_lost(err) => {
                        log::error!(
                            "[unbound-app] Shared GPU device lost during acquire on {id:?} (frame={frame_number}): {err:?}"
                        );
                        ctx.frame_dropped = true;
                        device_lost_origin = Some(DeviceLostOrigin {
                            stage: DeviceLostStage::Acquire,
                            window_id: id,
                            frame: frame_number,
                        });
                    }
                    _ => {
                        ctx.frame_dropped = true;
                    }
                }
            }
        } else if short_circuit_present {
            let skipped_at = Instant::now();
            ctx.runtime
                .clear_snapshot_pool_suppress_auto_capture_this_frame();
            state.pacer.on_skipped_present(skipped_at);
            ctx.runtime
                .context_mut()
                .sync_frame_pacing_telemetry(state.pacer.telemetry(skipped_at));
            ctx.runtime
                .context_mut()
                .sync_frame_headroom(state.pacer.frame_headroom(skipped_at));
        }

        // 新帧成功 present 后推进/完成显窗（护盾态下需满足多缓冲清零后解除 Cloak）；
        // 若未能 present 且处于护盾态，绝不放行未重绘脏帧，仅在超时或设备丢失时提交纯色清屏帧后解除 Cloak。
        if ctx.deferred_reveal.is_pending() {
            if let Some(action) = ctx.finish_deferred_reveal_on_window_with_context(
                state,
                window,
                !frame_presented,
                swapchain_recreated_this_frame,
                device_lost_origin.is_some(),
            ) {
                revealed_deferred_window = true;
                should_focus_revealed = action.activate_foreground
                    && !(ctx.config.role != WindowRole::Standard
                        && ctx.config.floating_policy.no_activate);
            }
        }

        // 干净帧成功 present 后立即完成隐藏或最小化并休眠；若未能正常 present 则走兜底路径。
        let completed_deferred_exit = ctx.deferred_hide.is_pending()
            && ctx.finish_deferred_hide_on_window(state, window, !frame_presented);
        let hid_deferred_window = completed_deferred_exit && !ctx.residency.is_visible();

        if let Some(origin) = device_lost_origin {
            if revealed_deferred_window {
                self.registry.set_visible(id, true);
                if should_focus_revealed && self.focused_window_id.is_none() {
                    self.focused_window_id = Some(id);
                }
                self.geometries_dirty = true;
            }
            if completed_deferred_exit {
                if hid_deferred_window {
                    self.registry.set_visible(id, false);
                }
                if self.focused_window_id == Some(id) {
                    self.focused_window_id = None;
                }
                self.geometries_dirty = true;
            }
            if had_video_activity {
                self.video_zero_copy_demoted = true;
            }
            if self.gpu_recovery_breaker.record_failure(Instant::now()) {
                let failures = self.gpu_recovery_breaker.consecutive_failures();
                let _ = crate::crash::report_runtime_fault(
                    crate::crash::RuntimeFaultKind::GpuDeviceLostCircuitBreaker {
                        consecutive_failures: failures,
                    },
                    format!(
                        "Shared GPU device lost {failures} consecutive times; halting recovery."
                    ),
                    origin.fault_detail("VK_ERROR_DEVICE_LOST"),
                );
                return self.prepare_app_exit_live();
            }
            match self.recover_shared_gpu(state, window, origin) {
                Ok(()) => {}
                Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker { summary, detail }) => {
                    log::error!("[unbound-app] {summary} ({detail})");
                    let failures = self.gpu_recovery_breaker.consecutive_failures().max(1);
                    let _ = crate::crash::report_runtime_fault(
                        crate::crash::RuntimeFaultKind::GpuDeviceLostCircuitBreaker {
                            consecutive_failures: failures,
                        },
                        summary,
                        detail,
                    );
                    return self.prepare_app_exit_live();
                }
                Err(SharedGpuRecoveryError::RecoverableFailed(err)) => {
                    log::error!("[unbound-app] Shared GPU recovery failed: {err}");
                    if self.gpu_recovery_breaker.record_failure(Instant::now()) {
                        let failures = self.gpu_recovery_breaker.consecutive_failures();
                        let _ = crate::crash::report_runtime_fault(
                            crate::crash::RuntimeFaultKind::GpuDeviceLostCircuitBreaker {
                                consecutive_failures: failures,
                            },
                            format!("Shared GPU recovery failed after {failures} attempts."),
                            err,
                        );
                        return self.prepare_app_exit_live();
                    }
                }
            }
            return Flow::Continue;
        }

        if let Some(metrics) = &ctx.frame_metrics {
            crate::window_runner::sync_caption_hit_contract(&ctx.runtime, metrics, os_scale);
        }

        let keep_animating = !completed_deferred_exit
            && (ctx.runtime.has_active_animations()
                || ctx.runtime.has_pending_dirty()
                || before_render_dirty != DirtyFlags::NONE
                || splash_keep_animating);
        state.pacer.set_animating(keep_animating);

        if revealed_deferred_window {
            self.registry.set_visible(id, true);
            if should_focus_revealed && self.focused_window_id.is_none() {
                self.focused_window_id = Some(id);
            }
            self.geometries_dirty = true;
        }
        if completed_deferred_exit {
            if hid_deferred_window {
                self.registry.set_visible(id, false);
            }
            if self.focused_window_id == Some(id) {
                self.focused_window_id = None;
            }
            self.geometries_dirty = true;
        }

        if let Some(committed_key) = committed_snapshot_key {
            let mut woke_peer = false;
            for slot in self.registry.iter_mut() {
                if slot.id != id
                    && slot
                        .context
                        .runtime
                        .should_request_redraw_after_snapshot_commit(committed_key)
                {
                    slot.context.runtime.invalidate_paint();
                    slot.context.note_pending_pacer_frame();
                    woke_peer = true;
                }
            }
            if woke_peer && let Some(waker) = &self.waker {
                waker();
            }
        }
        let _ = self.sync_all_window_geometries_to_runtimes_if_dirty();
        self.flush_shield_live_sync(id, state, window);
        self.flush_floating_live_sync(id, window);

        if self.drain_window_commands_live(id, state, window) == Flow::Exit {
            return Flow::Exit;
        }
        if self.should_exit_windowless_now() {
            return self.prepare_app_exit_live();
        }
        // 每帧渲染后同步 IME 门控与聚焦文本控件光标区域：仅在状态或物理像素区域变化时调用平台层。
        if let Some(ctx) = self.registry.get_mut(id) {
            let ime_needed = ctx.runtime.context().is_ime_allowed();
            if ctx.ime_allowed != Some(ime_needed) {
                ctx.ime_allowed = Some(ime_needed);
                window.set_ime_allowed(ime_needed);
            }
            let computed_area = crate::window_runner::focused_ime_cursor_area(&ctx.runtime);
            let explicit_override = std::mem::take(&mut ctx.explicit_ime_area_set);
            if let Some((x, y, width, height)) = ctx
                .ime_cursor_sync
                .resolve_auto_update(computed_area, explicit_override)
            {
                window.set_ime_cursor_area(
                    unbound_platform::PhysicalPosition::new(x, y),
                    unbound_platform::PhysicalSize::new(width, height),
                );
            }
        }
        self.sync_devtools_coordination();
        if let Some(surf) = self.devtools_windows.get_mut(&id) {
            let is_perf_panel = self.registry.get(id).is_some_and(|ctx| {
                ctx.runtime.inspector().devtools().active_panel
                    == unbound_devtools::DevToolsPanel::Performance
            });
            let host_changed = !matches!(report.diff, unbound_widgets::diff::SceneDiff::Identical)
                || report.aux_changed;
            if is_perf_panel || host_changed {
                surf.mark_dirty_throttled(Instant::now());
            }
        }
        if self.pending_app_exit {
            return self.prepare_app_exit_live();
        }
        if !self.drain_deferred_window_closes().is_empty() && self.registry.is_empty() {
            return Flow::Exit;
        }
        if should_exit_after_first_present {
            return self.prepare_app_exit_live();
        }
        Flow::Continue
    }
}

/// 按显式 [`crate::host_capabilities::HostProfile`] 启动多窗口共享设备应用（推荐显式入口）。
///
/// # Errors
/// 平台窗口创建或事件循环初始化失败时返回 [`PlatformError`]。
pub fn run_multi_window_with_host<A, F>(
    profile: crate::host_capabilities::HostProfile,
    primary_config: WindowConfig,
    factory: F,
) -> Result<(), PlatformError>
where
    A: Application + 'static,
    F: MultiWindowFactory<A> + 'static,
{
    run_multi_window_with_host_config(
        MultiWindowConfig::with_host(profile, primary_config),
        factory,
    )
}

/// 按显式宿主配置启动多窗口共享设备应用。
///
/// # Errors
/// 平台窗口创建或事件循环初始化失败时返回 [`PlatformError`]。
pub fn run_multi_window_with_host_config<A, F>(
    config: MultiWindowConfig<A>,
    factory: F,
) -> Result<(), PlatformError>
where
    A: Application + 'static,
    F: MultiWindowFactory<A> + 'static,
{
    run_multi_window_with_config(config, factory)
}

/// 使用显式构造的 [`MultiWindowConfig`] 启动多窗口共享设备应用（支持 `on_window_created` 与 `on_before_render` 钩子）。
///
/// # Errors
/// 平台窗口创建或事件循环初始化失败时返回 [`PlatformError`]。
pub fn run_multi_window_with_config<A, F>(
    config: MultiWindowConfig<A>,
    factory: F,
) -> Result<(), PlatformError>
where
    A: Application + 'static,
    F: MultiWindowFactory<A> + 'static,
{
    let mut startup_trace = crate::startup_trace::StartupTrace::from_env_and_args();
    startup_trace.mark(crate::startup_trace::StartupMilestone::MainEntry);

    let launch = crate::launch::launch_options();
    if config.should_route_headless(launch) {
        return run_multi_window_headless(config, factory, launch, startup_trace);
    }

    let (primary_config, coordinator) =
        prepare_multi_window_coordinator(config, factory, launch, startup_trace);
    PlatformWindow::new(&primary_config)?.run(coordinator)
}

/// 组装多窗口运行器启动期的主窗 [`WindowConfig`] 与 [`MultiWindowCoordinator`]（单一事实源）。
///
/// 严格保证 `prepare_startup_warmup_with_trace` 在构造 `MultiWindowCoordinator` 之前收敛，
/// 并通过 [`MultiWindowCoordinator::apply_startup_warmup`] 同步回写 `primary_config` 的
/// `win32_no_redirection_bitmap` 与延迟显窗可见态，杜绝 `PlatformWindow::new(&primary_config)`
/// 与协调器内部 `primary_config` 失步导致 Windows `WS_EX_NOREDIRECTIONBITMAP` 空白窗口。
fn prepare_multi_window_coordinator<A, F>(
    config: MultiWindowConfig<A>,
    factory: F,
    launch: crate::launch::LaunchOptions,
    startup_trace: crate::startup_trace::StartupTrace,
) -> (WindowConfig, MultiWindowCoordinator<A>)
where
    A: Application + 'static,
    F: MultiWindowFactory<A> + 'static,
{
    let host_capabilities = config.host_capabilities;
    let resolved_icon = config.app_icon.or_else(|| {
        host_capabilities
            .default_window_icon
            .then(crate::icon::AppIcon::framework_default)
    });
    let mut primary_config = host_capabilities.apply_to_window_config(config.primary_config);
    if let Some(ref icon) = resolved_icon {
        let initial_dark = unbound_platform::system_prefers_dark_mode().unwrap_or(false);
        primary_config = icon.apply_to_window_config_for_theme(primary_config, initial_dark);
    }
    let (warmup, remaining_trace) = if host_capabilities.desktop_startup_warmup {
        // 启动期并发重叠：先收敛字体库冷启、Windows GPU 预热、DComp 策略与零白屏延迟显窗，
        // 再用收敛后的 `primary_config` 构造协调器，确保原生建窗配置与 GPU 交换链策略严格一致。
        (
            Some(crate::startup_warmup::prepare_startup_warmup_with_trace(
                startup_trace,
                &mut primary_config,
                "Unbound Multi-Window App",
                config.pipeline_cache_path.clone(),
            )),
            None,
        )
    } else {
        (None, Some(startup_trace))
    };
    let mut coordinator =
        MultiWindowCoordinator::new_with_host(primary_config.clone(), host_capabilities, factory);
    coordinator.on_window_created = config.on_window_created;
    coordinator.on_before_render = config.on_before_render;
    coordinator.on_before_render_context = config.on_before_render_context;
    coordinator.on_before_gpu_recovery = config.on_before_gpu_recovery;
    coordinator.app_icon = resolved_icon;
    coordinator.primary_splash = config.splash;
    coordinator.primary_startup_handle = config.startup_handle;
    coordinator.pipeline_cache_path = config.pipeline_cache_path;
    if let Some(warmup) = warmup {
        coordinator.apply_startup_warmup(warmup);
    } else if let Some(startup_trace) = remaining_trace {
        coordinator.startup_trace = startup_trace;
    }
    #[cfg(feature = "control-plane")]
    {
        coordinator.control_config = config
            .control_plane_config
            .apply_launch_options_for_host(launch, &host_capabilities);
        coordinator.control_extension = config.control_extension;
        coordinator.control_custom_commands = config.custom_commands;
        coordinator.control_gateway_extension = config.gateway_extension;
    }
    #[cfg(not(feature = "control-plane"))]
    let _ = launch;
    (primary_config, coordinator)
}

/// 当运行器检测到无头启动模式时，自动分流至对应无头宿主（ADR-0082）。
fn run_multi_window_headless<A, F>(
    mut config: MultiWindowConfig<A>,
    factory: F,
    launch: crate::launch::LaunchOptions,
    mut startup_trace: crate::startup_trace::StartupTrace,
) -> Result<(), PlatformError>
where
    A: Application + 'static,
    F: MultiWindowFactory<A> + 'static,
{
    // 无头启动基准快路径：当开启 `UNBOUND_EXIT_AFTER_FIRST_PRESENT=1` 时，
    // 并发重叠真实 Vulkan 离屏 GPU + `SharedFontDb` 冷启与主壳首帧构建/渲染，
    // 完整采集 8 项 `StartupTrace` 里程碑后立即退出，供自动化 Cold/Warm 基准测试使用。
    if startup_trace.exit_after_first_present()
        && matches!(
            launch.mode,
            crate::launch::LaunchMode::HeadlessUi | crate::launch::LaunchMode::HeadlessSmoke
        )
    {
        let (w, h) =
            launch.resolve_viewport(config.primary_config.width, config.primary_config.height);
        config.primary_config.width = w.max(1);
        config.primary_config.height = h.max(1);

        let headless_cache_path = config.pipeline_cache_path.clone();
        let gpu_handle = std::thread::spawn(move || {
            let gpu_config = GpuConfig {
                app_name: "Unbound Headless Startup Bench".to_string(),
                pipeline_cache_path: headless_cache_path,
                ..Default::default()
            };
            Gpu::new(gpu_config)
        });
        let font_handle = std::thread::spawn(|| {
            let _ = unbound_text::global_shared_font_db();
        });

        let mut harness = crate::testing::VirtualDesktopHarness::new_with_host(
            config.primary_config.clone(),
            config.host_capabilities,
            factory,
        );
        harness.coordinator_mut().on_before_render = config.on_before_render;
        harness.coordinator_mut().on_before_render_context = config.on_before_render_context;
        startup_trace.mark(crate::startup_trace::StartupMilestone::WindowCreated);

        let gpu_opt = gpu_handle.join().ok().and_then(Result::ok).map(Arc::new);
        if let Some(ref gpu) = gpu_opt {
            startup_trace.set_pipeline_cache_hit(gpu.pipeline_cache_hit());
        }
        startup_trace.mark(crate::startup_trace::StartupMilestone::GpuReady);

        let _ = font_handle.join();
        startup_trace.mark(crate::startup_trace::StartupMilestone::TextReady);

        let _ = harness.step_frame(1.0 / 60.0);
        startup_trace.mark(crate::startup_trace::StartupMilestone::FirstFrameCpu);

        if let Some(gpu) = gpu_opt {
            if let Ok(mut renderer) = Renderer::new_shared_with_format(
                Arc::clone(&gpu),
                w.max(1),
                h.max(1),
                Some(unbound_gpu::pipeline::COLOR_FORMAT),
            ) {
                if let Ok(atlases) = AtlasSet::new(&gpu, 64).map(Arc::new) {
                    if renderer.install_atlases(Arc::clone(&atlases)).is_ok() {
                        if let Ok(mut batch) = gpu.begin_startup_upload_batch() {
                            atlases.record_init_first_pages(&gpu, &mut batch);
                            let _ = batch.finish();
                        }
                        let primary_id = harness.primary_window_id();
                        if let Some(rt) = harness.runtime(primary_id) {
                            let effective_scale = rt.context().effective_scale().max(0.25);
                            let camera =
                                Camera::ui((w.max(1) as f32, h.max(1) as f32), effective_scale);
                            let canvas_camera = rt.resolved_canvas_gpu_camera();
                            let scene = crate::scene_upload_with_canvas_camera(
                                rt.scene(),
                                &[],
                                camera,
                                canvas_camera,
                                1,
                                &[],
                                true,
                            );
                            let _ = renderer.render(&scene);
                        }
                    }
                }
                startup_trace.mark(crate::startup_trace::StartupMilestone::FirstPresent);
                let _ = unbound_text::trigger_background_font_scan();
                startup_trace.mark(crate::startup_trace::StartupMilestone::InteractiveReady);
                renderer.destroy();
            } else {
                startup_trace.mark(crate::startup_trace::StartupMilestone::FirstPresent);
                let _ = unbound_text::trigger_background_font_scan();
                startup_trace.mark(crate::startup_trace::StartupMilestone::InteractiveReady);
            }
            if let Ok(owned) = Arc::try_unwrap(gpu) {
                owned.destroy();
            }
        } else {
            startup_trace.mark(crate::startup_trace::StartupMilestone::FirstPresent);
            let _ = unbound_text::trigger_background_font_scan();
            startup_trace.mark(crate::startup_trace::StartupMilestone::InteractiveReady);
        }
        let _ = startup_trace.emit_to(&mut std::io::stderr());
        return Ok(());
    }
    #[cfg(feature = "control-plane")]
    {
        let ctl_cfg = config
            .control_plane_config
            .apply_launch_options_for_host(launch, &config.host_capabilities);
        match launch.mode {
            crate::launch::LaunchMode::HeadlessService => {
                crate::control_plane::run_headless_service_host(
                    ctl_cfg,
                    config.custom_commands,
                    config.gateway_extension,
                    None,
                )
                .map_err(|err| PlatformError::EventLoop(err.to_string()))
            }
            crate::launch::LaunchMode::HeadlessUi | crate::launch::LaunchMode::HeadlessSmoke => {
                let (w, h) = launch
                    .resolve_viewport(config.primary_config.width, config.primary_config.height);
                config.primary_config.width = w;
                config.primary_config.height = h;
                let hooks = crate::control_plane::HeadlessMultiWindowHooks {
                    host_capabilities: config.host_capabilities,
                    on_before_render: config.on_before_render,
                    on_before_render_context: config.on_before_render_context,
                    control_extension: config.control_extension,
                    custom_commands: config.custom_commands,
                    gateway_extension: config.gateway_extension,
                    on_harness_ready: None,
                    smoke_frames: launch.is_smoke().then_some(2),
                };
                crate::control_plane::run_headless_multi_window_host_with_hooks(
                    config.primary_config,
                    factory,
                    ctl_cfg,
                    hooks,
                    None,
                )
                .map_err(|err| PlatformError::EventLoop(err.to_string()))
            }
            crate::launch::LaunchMode::Windowed => Ok(()),
        }
    }

    #[cfg(not(feature = "control-plane"))]
    {
        if launch.offscreen {
            let _ = factory;
            return Err(PlatformError::EventLoop(
                "offscreen headless rendering requires the `control-plane` and `offscreen` features"
                    .to_owned(),
            ));
        }
        if launch.is_smoke() {
            let (w, h) =
                launch.resolve_viewport(config.primary_config.width, config.primary_config.height);
            config.primary_config.width = w;
            config.primary_config.height = h;
            let mut harness = crate::testing::VirtualDesktopHarness::new_with_host(
                config.primary_config,
                config.host_capabilities,
                factory,
            );
            harness.coordinator_mut().on_before_render = config.on_before_render;
            harness.coordinator_mut().on_before_render_context = config.on_before_render_context;
            for _ in 0..2 {
                let _ = harness.step_frame(1.0 / 60.0);
            }
            return Ok(());
        }
        let _ = factory;
        Err(PlatformError::EventLoop(
            "headless host requires the `control-plane` feature".to_owned(),
        ))
    }
}

/// Runs an outbound drag request and dispatches [`ExternalDragFeedback`] events to
/// `ctx.runtime` in real-time during the modal drag loop instead of buffering until exit,
/// then atomically cleans up pointer and drag-finished state.
pub(crate) fn run_outbound_drag_realtime<A: Application, R>(
    ctx: &mut WindowContext<A>,
    pacer: &mut FramePacer,
    request: &OutboundDragRequest,
    driver: OutboundDragModalDriver,
    mut on_redraw: impl FnMut(),
    runner: R,
) -> OutboundFileDragOutcome
where
    R: FnOnce(
        &OutboundDragRequest,
        OutboundDragModalDriver,
        Option<Box<dyn FnMut(ExternalDragFeedback)>>,
    ) -> Result<OutboundFileDragOutcome, PlatformError>,
{
    struct ScopedModalGuard<A: Application> {
        active: std::rc::Rc<std::cell::Cell<bool>>,
        runtime_addr: usize,
        _marker: std::marker::PhantomData<*mut AppRuntime<A>>,
    }
    impl<A: Application> Drop for ScopedModalGuard<A> {
        fn drop(&mut self) {
            self.active.set(false);
            // SAFETY: 守卫严格存活在调用者栈帧 `ctx` 生命周期内且位于同一 UI 线程。
            unsafe {
                let runtime = &mut *(self.runtime_addr as *mut AppRuntime<A>);
                runtime.finish_outbound_drag_handoff();
            }
        }
    }

    // 仅清理底层指针按压态并标记外拖接管，绝不向应用派发误杀内部拖拽会话的 `PointerCancel`。
    let _ = ctx.runtime.handoff_pointer_to_outbound_drag();
    let active = std::rc::Rc::new(std::cell::Cell::new(true));
    let runtime_ptr = std::ptr::NonNull::from(&mut ctx.runtime);
    let pacer_ptr = std::ptr::NonNull::from(&mut *pacer);
    let runtime_addr = runtime_ptr.as_ptr() as usize;
    let pacer_addr = pacer_ptr.as_ptr() as usize;
    let _guard = ScopedModalGuard::<A> {
        active: std::rc::Rc::clone(&active),
        runtime_addr,
        _marker: std::marker::PhantomData,
    };
    let redraw_ref: &mut dyn FnMut() = &mut on_redraw;
    let redraw_raw: *mut dyn FnMut() = std::ptr::from_mut(redraw_ref);
    // Erase the stack lifetime behind raw parts guarded by `ScopedModalGuard`.
    // SAFETY: `*mut dyn FnMut()` is a two-word fat pointer `(data, vtable)` on all Rust targets.
    let redraw_parts: [usize; 2] = unsafe { std::mem::transmute(redraw_raw) };

    let cb_active = std::rc::Rc::clone(&active);
    let callback: Box<dyn FnMut(ExternalDragFeedback)> = Box::new(move |fb| {
        if !cb_active.get() {
            return;
        }
        // SAFETY: `ScopedModalGuard` guarantees `cb_active` is true strictly while `ctx`
        // and `on_redraw` remain pinned on the caller's stack frame on the same UI thread.
        unsafe {
            let runtime = &mut *(runtime_addr as *mut AppRuntime<A>);
            let pacer = &mut *(pacer_addr as *mut FramePacer);
            let _ = runtime.notify_external_drag_feedback(fb);
            let now = Instant::now();
            pacer.note_activity(now);
            pacer.request_immediate(now);
            let redraw_fat: *mut dyn FnMut() = std::mem::transmute(redraw_parts);
            (&mut *redraw_fat)();
        }
    });

    let outcome = match runner(request, driver, Some(callback)) {
        Ok(outcome) => outcome,
        Err(error) => {
            eprintln!("[unbound-app] Outbound native drag failed: {error:?}");
            OutboundFileDragOutcome::Cancelled
        }
    };
    drop(_guard);
    let _ = ctx.runtime.notify_external_file_drag_finished(outcome);
    pacer.note_activity(Instant::now());
    on_redraw();
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AppContext, AppEvent, DirtyFlags, EventOutcome, ExternalTextureHandle, ViewBuilder,
    };
    use unbound_platform::RenderThrottlePolicy;

    struct TaggedApp {
        window_id: WindowId,
        events: Vec<String>,
    }

    impl Application for TaggedApp {
        type State = ();

        fn init(&mut self, _: &mut AppContext) {}

        fn reduce(&mut self, _: &mut (), event: AppEvent, _: &mut AppContext) -> EventOutcome {
            if let AppEvent::Custom { payload, .. } = event {
                self.events.push(payload.clone());
                return EventOutcome::new(DirtyFlags::PAINT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
            v.text_primary(
                self.window_id.0,
                format!("Window {}", self.window_id.0),
                14.0,
                400,
            );
        }
    }

    #[test]
    fn multi_window_isolates_events_commands_and_closing_preserves_survivors() {
        let primary_cfg = WindowConfig::default().with_title("Primary");
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });

        coord.register_headless_window(WindowId(1), primary_cfg);
        // 通过 OpenWindow 命令请求打开辅助窗口。
        coord
            .registry_mut()
            .get_mut(WindowId(1))
            .unwrap()
            .runtime
            .open_window(WindowConfig::default().with_title("Inspector"));
        assert!(coord.route_window_commands(WindowId(1)).is_empty());

        let next_cfg = coord
            .take_window_request()
            .expect("OpenWindow command should yield a pending WindowConfig");
        assert_eq!(next_cfg.title, "Inspector");
        coord.register_headless_window(WindowId(2), next_cfg);
        assert_eq!(coord.registry().len(), 2);
        assert_eq!(coord.registry().primary(), Some(WindowId(1)));

        // 向窗口 1 与窗口 2 分别投递独立事件，互不串扰。
        coord
            .registry_mut()
            .get_mut(WindowId(1))
            .unwrap()
            .runtime
            .dispatch(AppEvent::Custom {
                id: 1,
                payload: "only-win-1".into(),
            });
        coord
            .registry_mut()
            .get_mut(WindowId(2))
            .unwrap()
            .runtime
            .dispatch(AppEvent::Custom {
                id: 2,
                payload: "only-win-2".into(),
            });
        assert_eq!(
            coord
                .registry()
                .get(WindowId(1))
                .unwrap()
                .runtime
                .app()
                .events,
            vec!["only-win-1"]
        );
        assert_eq!(
            coord
                .registry()
                .get(WindowId(2))
                .unwrap()
                .runtime
                .app()
                .events,
            vec!["only-win-2"]
        );

        // 通过 CloseWindow 关闭辅助窗口 2，窗口 1 保持完整无损。
        coord
            .registry_mut()
            .get_mut(WindowId(1))
            .unwrap()
            .runtime
            .close_window(WindowId(2));
        let closed = coord.route_window_commands(WindowId(1));
        assert_eq!(closed, vec![WindowId(2)]);
        assert_eq!(coord.take_window_close_requests(), vec![WindowId(2)]);
        assert!(coord.take_window_close_requests().is_empty());
        assert_eq!(coord.registry().len(), 1);
        assert!(coord.registry().get(WindowId(2)).is_none());
        assert_eq!(
            coord
                .registry()
                .get(WindowId(1))
                .unwrap()
                .runtime
                .app()
                .events,
            vec!["only-win-1"]
        );
    }

    #[test]
    fn mixed_throttling_suspends_only_occluded_window_without_blocking_active_window() {
        let cfg = WindowConfig::default();
        let mut coord =
            MultiWindowCoordinator::new(cfg.clone(), |id: WindowId, _: &WindowConfig| TaggedApp {
                window_id: id,
                events: Vec::new(),
            });
        coord.register_headless_window(WindowId(1), cfg.clone());
        coord.register_headless_window(WindowId(2), cfg);

        let policy = RenderThrottlePolicy::default();
        let mut pacer1 = FramePacer::at_60_hz();
        let mut pacer2 = FramePacer::at_60_hz();
        coord
            .registry_mut()
            .get_mut(WindowId(1))
            .unwrap()
            .set_pacer_throttle_policy(policy);
        coord
            .registry_mut()
            .get_mut(WindowId(2))
            .unwrap()
            .set_pacer_throttle_policy(policy);

        // 窗口 1 被完全遮挡进入暂停态，窗口 2 失焦但仍可见，按 ADR-0030/ADR-0023 独立保持活跃不降帧。
        let t0 = Instant::now();
        coord
            .registry_mut()
            .get_mut(WindowId(1))
            .unwrap()
            .set_pacer_occluded(true);
        coord
            .registry_mut()
            .get_mut(WindowId(2))
            .unwrap()
            .set_pacer_focused(false);
        coord
            .registry_mut()
            .get_mut(WindowId(1))
            .unwrap()
            .flush_pending_to_platform_pacer(&mut pacer1, t0);
        coord
            .registry_mut()
            .get_mut(WindowId(2))
            .unwrap()
            .flush_pending_to_platform_pacer(&mut pacer2, t0);
        pacer2.note_activity(t0);
        assert_eq!(
            pacer2.throttle_state(t0 + std::time::Duration::from_secs(5)),
            unbound_platform::RenderThrottleState::Active
        );

        assert!(
            coord
                .registry_mut()
                .get_mut(WindowId(1))
                .unwrap()
                .should_skip_frame_for_throttle()
        );
        assert!(
            !coord
                .registry_mut()
                .get_mut(WindowId(2))
                .unwrap()
                .should_skip_frame_for_throttle()
        );

        // 窗口 2 活跃动画时，协调器 `next_wake()` 仅返回离散应用定时器，
        // 由平台层 `compute_global_next_wake` 以窗口单一 `FramePacer` 为真相源产出窗口 2 的唤醒时刻。
        pacer2.set_animating(true);
        assert!(
            unbound_platform::compute_global_next_wake(
                [&pacer1, &pacer2],
                coord.next_wake(),
                Instant::now(),
            )
            .is_some()
        );

        // 窗口 2 可独立正常出帧。
        let report_b = coord
            .registry_mut()
            .get_mut(WindowId(2))
            .unwrap()
            .runtime
            .frame(0.0);
        assert!(report_b.primitives > 0);
    }

    #[test]
    fn shared_gpu_and_atlas_handles_use_arc_ptr_identity() {
        // 验证共享句柄封装语义与主窗口关闭提升规则。
        let cfg = WindowConfig::default();
        let mut coord =
            MultiWindowCoordinator::new(cfg.clone(), |id: WindowId, _: &WindowConfig| TaggedApp {
                window_id: id,
                events: Vec::new(),
            });
        coord.register_headless_window(WindowId(10), cfg.clone());
        coord.register_headless_window(WindowId(20), cfg);
        assert_eq!(coord.registry().primary(), Some(WindowId(10)));
        assert!(coord.close_window(WindowId(10)));
        assert_eq!(coord.registry().primary(), Some(WindowId(20)));
        assert!(coord.shared_gpu().is_none());
    }

    #[test]
    fn l2_multi_window_atlas_uploads_target_independent_window_atlases() {
        // 验证双窗口各自持有独立的字形缓存与图集目标：窗口 2 上传字形不会覆盖窗口 1，
        // 且窗口 2 的图集不会保持为空。
        struct HeadlessAtlasTarget {
            uploads: std::sync::Mutex<Vec<unbound_gpu::AtlasUpload>>,
        }

        impl HeadlessAtlasTarget {
            fn new() -> Self {
                Self {
                    uploads: std::sync::Mutex::new(Vec::new()),
                }
            }

            fn push_batch(&self, batch: &[unbound_gpu::AtlasUpload]) {
                self.uploads
                    .lock()
                    .expect("lock")
                    .extend(batch.iter().cloned());
            }

            fn len(&self) -> usize {
                self.uploads.lock().expect("lock").len()
            }

            fn snapshot(&self) -> Vec<(u32, u32, u32, Vec<u8>)> {
                self.uploads
                    .lock()
                    .expect("lock")
                    .iter()
                    .map(|u| (u.layer, u.x, u.y, u.data.clone()))
                    .collect()
            }
        }

        let cfg = WindowConfig::default();
        let mut coord =
            MultiWindowCoordinator::new(cfg.clone(), |id: WindowId, _: &WindowConfig| TaggedApp {
                window_id: id,
                events: Vec::new(),
            });
        coord.register_headless_window(WindowId(1), cfg.clone());
        coord.register_headless_window(WindowId(2), cfg);

        let report_1 = coord
            .registry_mut()
            .get_mut(WindowId(1))
            .unwrap()
            .runtime
            .frame(0.0);
        let report_2 = coord
            .registry_mut()
            .get_mut(WindowId(2))
            .unwrap()
            .runtime
            .frame(0.0);

        assert!(
            !report_1.atlas_uploads.is_empty(),
            "Window 1 text must produce glyph atlas uploads"
        );
        assert!(
            !report_2.atlas_uploads.is_empty(),
            "Window 2 text must produce glyph atlas uploads"
        );

        // 两个窗口各自从独立 GlyphCache 分配，因此均从 (layer=0, x=0, y=0) 起分配槽位；
        // 若错误共享同一个 AtlasSet，窗口 2 将直接覆盖窗口 1 的字形槽位。
        assert_eq!(
            (
                report_1.atlas_uploads[0].layer,
                report_1.atlas_uploads[0].x,
                report_1.atlas_uploads[0].y,
            ),
            (0, 0, 0)
        );
        assert_eq!(
            (
                report_2.atlas_uploads[0].layer,
                report_2.atlas_uploads[0].x,
                report_2.atlas_uploads[0].y,
            ),
            (0, 0, 0)
        );

        let atlas_1 = Arc::new(HeadlessAtlasTarget::new());
        let atlas_2 = Arc::new(HeadlessAtlasTarget::new());
        assert!(!Arc::ptr_eq(&atlas_1, &atlas_2));

        atlas_1.push_batch(&report_1.atlas_uploads);
        let win1_before = atlas_1.snapshot();
        assert_eq!(atlas_2.len(), 0);

        atlas_2.push_batch(&report_2.atlas_uploads);
        assert_eq!(
            atlas_1.snapshot(),
            win1_before,
            "uploading Window 2 glyphs must not alter Window 1 atlas"
        );
        assert!(
            atlas_2.len() > 0,
            "Window 2 atlas must receive its own glyph uploads"
        );
    }

    #[test]
    fn multi_window_theme_transition_shares_timestamp_and_skips_suspended_windows() {
        struct DummyApp;
        impl Application for DummyApp {
            type State = ();
            fn init(&mut self, _ctx: &mut crate::AppContext) {}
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

        let cfg = WindowConfig::default();
        let mut win_a = WindowContext::new(DummyApp, &cfg);
        let mut win_b = WindowContext::new(DummyApp, &cfg);
        let mut win_suspended = WindowContext::new(DummyApp, &cfg);

        // 首帧全部强制瞬切至 Dark。
        assert!(win_a.sync_theme_state_at(0.0, 0.0, unbound_anim::MotionPolicy::normal()));
        assert!(win_b.sync_theme_state_at(0.0, 0.0, unbound_anim::MotionPolicy::normal()));
        assert!(win_suspended.sync_theme_state_at(0.0, 0.0, unbound_anim::MotionPolicy::normal()));
        assert!(!win_a.theme_driver.is_active());

        // 第三个窗口进入 Suspended 停绘态。
        win_suspended.set_pacer_minimized(true);
        assert!(win_suspended.should_skip_frame_for_throttle());

        // 全局切换至 Light，所有可见窗口共享 trigger_secs = 1.0。
        win_a.runtime.set_theme(ThemeKind::Light);
        win_b.runtime.set_theme(ThemeKind::Light);
        win_suspended.runtime.set_theme(ThemeKind::Light);

        // 校验零布局重排不变量：清空脏标记后推进过渡帧，脏标记保持 NONE。
        let _ = win_a.runtime.frame(0.0);
        assert_eq!(win_a.runtime.dirty(), crate::DirtyFlags::NONE);

        assert!(win_a.sync_theme_state_at(1.10, 1.0, unbound_anim::MotionPolicy::normal()));
        assert!(win_b.sync_theme_state_at(1.10, 1.0, unbound_anim::MotionPolicy::normal()));
        assert_eq!(win_a.runtime.dirty(), crate::DirtyFlags::NONE);
        // 两可见窗口进度与当前 LUT 表面色严格一致。
        assert!((win_a.theme_driver.progress() - win_b.theme_driver.progress()).abs() < 1e-6);
        assert_eq!(
            win_a
                .theme_driver
                .lut()
                .color(unbound_theme::Token::SURFACE),
            win_b
                .theme_driver
                .lut()
                .color(unbound_theme::Token::SURFACE)
        );

        // Suspended 窗口不唤醒重绘。
        assert!(!win_suspended.sync_theme_state_at(
            1.10,
            1.0,
            unbound_anim::MotionPolicy::normal()
        ));
        assert!(!win_suspended.theme_driver.is_active());

        // 恢复可见后直接吸附终态 Light（t = 1.0），不补播过期动画。
        win_suspended.set_pacer_minimized(false);
        assert!(!win_suspended.should_skip_frame_for_throttle());
        assert!(!win_suspended.theme_driver.is_active());
        assert_eq!(win_suspended.theme_driver.target_kind(), ThemeKind::Light);
        assert_eq!(win_suspended.theme_driver.progress(), 1.0);
    }

    #[test]
    fn multi_window_high_contrast_transition_with_backdrop_flip_stays_synchronized_and_snaps_suspended()
     {
        struct DummyApp;
        impl Application for DummyApp {
            type State = ();
            fn init(&mut self, _ctx: &mut crate::AppContext) {}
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

        let cfg = WindowConfig::default();
        let mut win_a = WindowContext::new(DummyApp, &cfg);
        let mut win_b = WindowContext::new(DummyApp, &cfg);
        let mut win_suspended = WindowContext::new(DummyApp, &cfg);

        win_a.theme_driver.set_transparent_backdrop(true);
        win_b.theme_driver.set_transparent_backdrop(true);
        win_suspended.theme_driver.set_transparent_backdrop(true);

        // 首帧全部瞬切至 Dark (transparent=true)。
        assert!(win_a.sync_theme_state_at(0.0, 0.0, unbound_anim::MotionPolicy::normal()));
        assert!(win_b.sync_theme_state_at(0.0, 0.0, unbound_anim::MotionPolicy::normal()));
        assert!(win_suspended.sync_theme_state_at(0.0, 0.0, unbound_anim::MotionPolicy::normal()));

        // 第三个窗口进入 Suspended 停绘态。
        win_suspended.set_pacer_minimized(true);
        assert!(win_suspended.should_skip_frame_for_throttle());

        // 全局切入 HighContrast，共享触发时钟 1.0。
        win_a.runtime.set_theme(ThemeKind::HighContrast);
        win_b.runtime.set_theme(ThemeKind::HighContrast);
        win_suspended.runtime.set_theme(ThemeKind::HighContrast);

        let _ = win_a.runtime.frame(0.0);
        assert_eq!(win_a.runtime.dirty(), crate::DirtyFlags::NONE);

        // 第 N 帧起跑并模拟同帧 sync_appearance 关闭透明后景。
        assert!(win_a.sync_theme_state_at(1.0, 1.0, unbound_anim::MotionPolicy::normal()));
        assert!(win_b.sync_theme_state_at(1.0, 1.0, unbound_anim::MotionPolicy::normal()));
        win_a.theme_driver.set_transparent_backdrop(false);
        win_b.theme_driver.set_transparent_backdrop(false);

        // 次帧与中段：所有可见窗口保持平滑过渡且进度与表面色完全一致，零布局重排。
        assert!(win_a.sync_theme_state_at(1.12, 1.0, unbound_anim::MotionPolicy::normal()));
        assert!(win_b.sync_theme_state_at(1.12, 1.0, unbound_anim::MotionPolicy::normal()));
        assert_eq!(win_a.runtime.dirty(), crate::DirtyFlags::NONE);
        assert!(win_a.theme_driver.is_active());
        assert!(win_b.theme_driver.is_active());
        assert!((win_a.theme_driver.progress() - win_b.theme_driver.progress()).abs() < 1e-6);
        assert_eq!(
            win_a
                .theme_driver
                .lut()
                .color(unbound_theme::Token::SURFACE),
            win_b
                .theme_driver
                .lut()
                .color(unbound_theme::Token::SURFACE)
        );

        // Suspended 窗口不唤醒。
        assert!(!win_suspended.sync_theme_state_at(
            1.12,
            1.0,
            unbound_anim::MotionPolicy::normal()
        ));
        assert!(!win_suspended.theme_driver.is_active());

        // 恢复可见时直接吸附终态 HighContrast。
        win_suspended.theme_driver.set_transparent_backdrop(false);
        win_suspended.set_pacer_minimized(false);
        assert!(!win_suspended.should_skip_frame_for_throttle());
        assert!(!win_suspended.theme_driver.is_active());
        assert_eq!(
            win_suspended.theme_driver.target_kind(),
            ThemeKind::HighContrast
        );
        assert_eq!(win_suspended.theme_driver.progress(), 1.0);

        // 终态收敛后再切回 Dark 并翻转 transparent_backdrop=true，两可见窗依然同步过渡。
        assert!(win_a.sync_theme_state_at(1.24, 1.0, unbound_anim::MotionPolicy::normal()));
        assert!(win_b.sync_theme_state_at(1.24, 1.0, unbound_anim::MotionPolicy::normal()));
        assert!(!win_a.theme_driver.is_active());
        assert!(!win_b.theme_driver.is_active());

        win_a.runtime.set_theme(ThemeKind::Dark);
        win_b.runtime.set_theme(ThemeKind::Dark);
        assert!(win_a.sync_theme_state_at(2.0, 2.0, unbound_anim::MotionPolicy::normal()));
        assert!(win_b.sync_theme_state_at(2.0, 2.0, unbound_anim::MotionPolicy::normal()));
        win_a.theme_driver.set_transparent_backdrop(true);
        win_b.theme_driver.set_transparent_backdrop(true);

        assert!(win_a.sync_theme_state_at(2.12, 2.0, unbound_anim::MotionPolicy::normal()));
        assert!(win_b.sync_theme_state_at(2.12, 2.0, unbound_anim::MotionPolicy::normal()));
        assert!(win_a.theme_driver.is_active());
        assert!(win_b.theme_driver.is_active());
        assert!((win_a.theme_driver.progress() - win_b.theme_driver.progress()).abs() < 1e-6);
        assert_eq!(
            win_a
                .theme_driver
                .lut()
                .color(unbound_theme::Token::SURFACE),
            win_b
                .theme_driver
                .lut()
                .color(unbound_theme::Token::SURFACE)
        );
    }

    #[test]
    fn reduced_motion_forces_instant_theme_snap_in_runner() {
        struct DummyApp;
        impl Application for DummyApp {
            type State = ();
            fn init(&mut self, _ctx: &mut crate::AppContext) {}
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

        let cfg = WindowConfig::default();
        let mut win = WindowContext::new(DummyApp, &cfg);
        assert!(win.sync_theme_state_at(0.0, 0.0, unbound_anim::MotionPolicy::normal()));

        win.runtime.set_theme(ThemeKind::Light);
        // 系统开启减弱动画（reduced_motion = true）：立即到达终态，不进入过渡态。
        assert!(win.sync_theme_state_at(1.0, 1.0, unbound_anim::MotionPolicy::reduced()));
        assert!(!win.theme_driver.is_active());
        assert_eq!(win.theme_driver.target_kind(), ThemeKind::Light);
        assert_eq!(win.theme_driver.progress(), 1.0);
    }

    #[test]
    fn ghost_and_floating_island_lifecycle_and_focus_isolation() {
        let primary_cfg = WindowConfig::default().with_title("Primary");
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
        coord.register_headless_window(WindowId(1), primary_cfg);
        assert_eq!(coord.focused_window_id(), Some(WindowId(1)));

        let (ghost_cfg, _) = crate::FloatingWindowSpec::ghost("Hover Ghost", 280, 160).build();
        coord.register_headless_floating_window(WindowId(2), ghost_cfg);
        assert_eq!(coord.window_role(WindowId(2)), Some(WindowRole::Ghost));
        assert_eq!(coord.window_visible(WindowId(2)), Some(false));
        assert_eq!(coord.window_generation(WindowId(2)), Some(1));
        assert_eq!(coord.focused_window_id(), Some(WindowId(1)));

        // 无激活显示幽灵窗与模拟焦点事件均不得抢占主窗口焦点。
        coord
            .registry_mut()
            .get_mut(WindowId(1))
            .unwrap()
            .runtime
            .set_window_visible_no_activate(WindowId(2), true);
        assert!(coord.route_window_commands(WindowId(1)).is_empty());
        assert_eq!(coord.window_visible(WindowId(2)), Some(true));
        coord.simulate_window_focus_event(WindowId(2), true);
        assert_eq!(coord.focused_window_id(), Some(WindowId(1)));

        // 注册悬浮浮岛同样不抢占主窗口焦点。
        let (island_cfg, _) =
            crate::FloatingWindowSpec::floating_island("Media Island", 320, 88).build();
        coord.register_headless_floating_window(WindowId(3), island_cfg);
        assert_eq!(
            coord.window_role(WindowId(3)),
            Some(WindowRole::FloatingIsland)
        );
        assert_eq!(coord.window_visible(WindowId(3)), Some(true));
        coord.simulate_window_focus_event(WindowId(3), true);
        assert_eq!(coord.focused_window_id(), Some(WindowId(1)));
    }

    #[test]
    fn floating_hot_toggles_preserve_generation_and_never_recreate() {
        let primary_cfg = WindowConfig::default().with_title("Primary");
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
        coord.register_headless_window(WindowId(1), primary_cfg);

        let (island_cfg, _) =
            crate::FloatingWindowSpec::floating_island("Island", 300, 100).build();
        coord.register_headless_floating_window(WindowId(2), island_cfg);
        assert_eq!(coord.window_generation(WindowId(2)), Some(1));

        let rt = &mut coord.registry_mut().get_mut(WindowId(1)).unwrap().runtime;
        rt.set_window_click_through(WindowId(2), true);
        rt.set_window_always_on_top(WindowId(2), false);
        rt.set_window_visible_no_activate(WindowId(2), false);
        let target_rect = ScreenRect::new(200, 150, 340, 120);
        rt.set_window_outer_rect(WindowId(2), target_rect);
        assert!(coord.route_window_commands(WindowId(1)).is_empty());

        // 全部运行期热切换不得销毁重建窗口（generation 保持为 1）。
        assert_eq!(coord.window_generation(WindowId(2)), Some(1));
        let policy = coord.floating_policy(WindowId(2)).unwrap();
        assert!(policy.click_through);
        assert!(!policy.always_on_top);
        assert_eq!(coord.window_visible(WindowId(2)), Some(false));
        assert_eq!(coord.window_outer_rect(WindowId(2)), Some(target_rect));
        assert_eq!(coord.focused_window_id(), Some(WindowId(1)));
    }

    #[test]
    fn multi_monitor_negative_coordinates_edge_snap_and_clamping() {
        let primary_cfg = WindowConfig::default().with_title("Primary");
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
        coord.set_headless_work_areas(vec![
            MonitorWorkArea {
                monitor_bounds: ScreenRect::new(0, 0, 1920, 1080),
                work_area: ScreenRect::new(0, 0, 1920, 1040),
                scale_factor: 1.0,
                is_primary: true,
            },
            MonitorWorkArea {
                monitor_bounds: ScreenRect::new(-1920, 0, 1920, 1080),
                work_area: ScreenRect::new(-1920, 0, 1920, 1040),
                scale_factor: 1.25,
                is_primary: false,
            },
        ]);
        coord.register_headless_window(WindowId(1), primary_cfg);

        let (island_cfg, _) =
            crate::FloatingWindowSpec::floating_island("Left Monitor Island", 300, 100).build();
        coord.register_headless_floating_window(WindowId(2), island_cfg);

        // 越界矩形应钳制到负坐标辅屏工作区内。
        coord
            .registry_mut()
            .get_mut(WindowId(1))
            .unwrap()
            .runtime
            .set_window_outer_rect(WindowId(2), ScreenRect::new(-2100, -50, 300, 100));
        assert!(coord.route_window_commands(WindowId(1)).is_empty());
        assert_eq!(
            coord.window_outer_rect(WindowId(2)),
            Some(ScreenRect::new(-1920, 0, 300, 100))
        );

        // 靠近负坐标辅屏左边缘（阈值 24px 内）应自动磁吸至 x = -1920 并记录相对锚点。
        coord
            .registry_mut()
            .get_mut(WindowId(1))
            .unwrap()
            .runtime
            .snap_floating_window(WindowId(2), ScreenRect::new(-1908, 220, 300, 100), 24);
        assert!(coord.route_window_commands(WindowId(1)).is_empty());
        let snapped = coord.window_outer_rect(WindowId(2)).unwrap();
        assert_eq!(snapped.x, -1920);
        assert!(coord.last_snap_anchor(WindowId(2)).is_some());
    }

    #[test]
    fn closing_last_standard_window_cascade_closes_floating_windows_and_never_promotes_ghost() {
        let primary_cfg = WindowConfig::default().with_title("Primary");
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
        coord.register_headless_window(WindowId(1), primary_cfg.clone());
        let (ghost_cfg, _) = crate::FloatingWindowSpec::ghost("Ghost", 240, 120).build();
        coord.register_headless_floating_window(WindowId(2), ghost_cfg);
        coord.register_headless_window(WindowId(3), primary_cfg);
        let (island_cfg, _) = crate::FloatingWindowSpec::floating_island("Island", 260, 80).build();
        coord.register_headless_floating_window(WindowId(4), island_cfg);

        // 关闭主 Standard 窗口 1 时，绝不将 Ghost(2) 提升为主窗口，而应提升 Standard(3)。
        assert!(coord.close_window(WindowId(1)));
        assert_eq!(coord.registry().primary(), Some(WindowId(3)));

        // 关闭最后一个 Standard 窗口 3 时，应级联关闭剩余全部 Ghost(2) 与 FloatingIsland(4)。
        assert!(coord.close_window(WindowId(3)));
        assert!(coord.registry().is_empty());
        assert_eq!(coord.registry().primary(), None);
        let closed_reqs = coord.take_window_close_requests();
        assert!(closed_reqs.contains(&WindowId(2)));
        assert!(closed_reqs.contains(&WindowId(4)));
    }

    #[test]
    fn floating_capabilities_degrade_deterministically_across_backends() {
        let primary_cfg = WindowConfig::default().with_title("Primary");
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        coord.register_headless_window(WindowId(1), primary_cfg);
        let (ghost_cfg, _) = crate::FloatingWindowSpec::ghost("Ghost", 260, 140).build();
        coord.register_headless_floating_window(WindowId(2), ghost_cfg);

        // Win32 全量能力。
        coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
        let win32 = coord.floating_policy(WindowId(2)).unwrap();
        assert!(
            win32.no_activate && win32.always_on_top && win32.skip_taskbar && win32.click_through
        );

        // X11 默认能力。
        coord.set_headless_capabilities(FloatingWindowCapabilities::x11_default());
        let x11 = coord.floating_policy(WindowId(2)).unwrap();
        assert!(x11.always_on_top && x11.skip_taskbar && x11.click_through);

        // Wayland xdg_toplevel 回退能力：保留 click_through，降级 always_on_top 与 no_activate。
        coord.set_headless_capabilities(FloatingWindowCapabilities::wayland_xdg_fallback());
        let wayland = coord.floating_policy(WindowId(2)).unwrap();
        assert!(!wayland.always_on_top);
        assert!(!wayland.no_activate);
        assert!(wayland.click_through);
    }

    #[test]
    fn hit_test_screen_window_short_circuits_on_external_occlusion_and_desktop_blank() {
        let mut coord = MultiWindowCoordinator::new(
            WindowConfig::default(),
            |id: WindowId, _cfg: &WindowConfig| TaggedApp {
                window_id: id,
                events: Vec::new(),
            },
        );
        let bottom_id = WindowId(10);
        let top_id = WindowId(20);

        let cfg_bottom = WindowConfig {
            width: 600,
            height: 400,
            position: WindowPosition::Physical { x: 0, y: 0 },
            ..WindowConfig::default()
        };
        coord.register_headless_window(bottom_id, cfg_bottom);
        assert!(coord.set_window_hwnd(bottom_id, Some(1001)));

        let cfg_top = WindowConfig {
            width: 200,
            height: 200,
            position: WindowPosition::Physical { x: 400, y: 0 },
            ..WindowConfig::default()
        };
        coord.register_headless_window(top_id, cfg_top);
        assert!(coord.set_window_hwnd(top_id, Some(2002)));

        let virtual_dnd = Arc::new(unbound_platform::VirtualPlatformDnD::new());
        let app_pid = std::process::id();
        virtual_dnd.set_z_order_sandwich_fixture(
            app_pid,
            (1001, ScreenRect::new(0, 0, 600, 400)),
            (
                9999,
                app_pid.wrapping_add(77),
                ScreenRect::new(100, 50, 300, 300),
            ),
            (2002, ScreenRect::new(400, 0, 200, 200)),
        );
        coord.set_drag_probe(virtual_dnd);

        // 指针落在第三方遮挡窗区域内：必须严格短路返回 None（不穿透命中底层自有窗）。
        assert_eq!(
            coord.hit_test_screen_window_excluding(Vec2::new(200.0, 150.0), None),
            None
        );
        assert_eq!(
            coord.probe_os_topmost_window_hint(Vec2::new(200.0, 150.0), &[]),
            unbound_workspace::OsTopmostWindowHint::OccludedOrExternal
        );

        // 指针落在未遮挡的底层自有窗露出区：准确命中 bottom_id。
        let hit_bottom = coord.hit_test_screen_window_excluding(Vec2::new(40.0, 40.0), None);
        assert_eq!(hit_bottom.map(|(id, _)| id), Some(bottom_id));

        // 指针落在顶层自有窗区域：准确命中 top_id。
        let hit_top = coord.hit_test_screen_window_excluding(Vec2::new(450.0, 80.0), None);
        assert_eq!(hit_top.map(|(id, _)| id), Some(top_id));

        // 指针落在纯桌面空白区域：短路返回 None 与 OccludedOrExternal。
        assert_eq!(
            coord.hit_test_screen_window_excluding(Vec2::new(900.0, 900.0), None),
            None
        );
        assert_eq!(
            coord.probe_os_topmost_window_hint(Vec2::new(900.0, 900.0), &[]),
            unbound_workspace::OsTopmostWindowHint::OccludedOrExternal
        );
    }

    #[test]
    fn hit_test_screen_window_falls_back_to_mru_when_os_z_order_unsupported() {
        let mut coord = MultiWindowCoordinator::new(
            WindowConfig::default(),
            |id: WindowId, _cfg: &WindowConfig| TaggedApp {
                window_id: id,
                events: Vec::new(),
            },
        );
        let win_a = WindowId(1);
        let win_b = WindowId(2);

        let cfg_a = WindowConfig {
            width: 400,
            height: 300,
            position: WindowPosition::Physical { x: 0, y: 0 },
            ..WindowConfig::default()
        };
        coord.register_headless_window(win_a, cfg_a);
        assert!(coord.set_window_hwnd(win_a, Some(3001)));

        let cfg_b = WindowConfig {
            width: 400,
            height: 300,
            position: WindowPosition::Physical { x: 0, y: 0 },
            ..WindowConfig::default()
        };
        coord.register_headless_window(win_b, cfg_b);
        assert!(coord.set_window_hwnd(win_b, Some(3002)));

        let virtual_dnd = Arc::new(unbound_platform::VirtualPlatformDnD::new());
        virtual_dnd.set_z_order_unsupported(true);
        coord.set_drag_probe(virtual_dnd);

        // win_b 后注册且自动进入 MRU 栈顶，Unsupported 回退优先命中 win_b。
        let hit_b = coord.hit_test_screen_window_excluding(Vec2::new(100.0, 100.0), None);
        assert_eq!(hit_b.map(|(id, _)| id), Some(win_b));

        // 激活 win_a 后，MRU 栈顶切换为 win_a，同一重叠点命中 win_a。
        coord.record_window_activated(win_a);
        let hit_a = coord.hit_test_screen_window_excluding(Vec2::new(100.0, 100.0), None);
        assert_eq!(hit_a.map(|(id, _)| id), Some(win_a));
        assert_eq!(
            coord.probe_os_topmost_window_hint(Vec2::new(100.0, 100.0), &[]),
            unbound_workspace::OsTopmostWindowHint::Unconstrained
        );
    }

    #[test]
    fn global_window_geometry_api_syncs_outer_bounds_and_screen_hit_test() {
        let primary_cfg = WindowConfig {
            title: "Primary".to_owned(),
            width: 400,
            height: 300,
            position: WindowPosition::Physical { x: 100, y: 50 },
            ..WindowConfig::default()
        };
        let secondary_cfg = WindowConfig {
            title: "Secondary".to_owned(),
            width: 300,
            height: 200,
            position: WindowPosition::Physical { x: 600, y: 120 },
            ..WindowConfig::default()
        };
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());

        let win_a = WindowId(1);
        let win_b = WindowId(2);
        let ghost_id = WindowId(3);
        coord.register_headless_window(win_a, primary_cfg);
        coord.register_headless_window(win_b, secondary_cfg);

        assert_eq!(coord.outer_position(win_a), Some((100, 50)));
        assert_eq!(
            coord.outer_bounds(win_a),
            Some(ScreenRect::new(100, 50, 400, 300))
        );
        assert_eq!(coord.outer_position(win_b), Some((600, 120)));
        assert_eq!(
            coord.outer_bounds(win_b),
            Some(ScreenRect::new(600, 120, 300, 200))
        );

        // Moving and scaling window B updates coordinator and AppContext snapshots.
        assert!(coord.set_window_screen_origin(win_b, (700, 150)));
        assert!(coord.set_window_os_scale(win_b, 2.0));
        assert_eq!(coord.outer_position(win_b), Some((700, 150)));
        assert_eq!(
            coord.outer_bounds(win_b),
            Some(ScreenRect::new(700, 150, 300, 200))
        );

        // Register a click-through ghost overlapping window B; screen hit-testing must skip it.
        let (ghost_cfg, _) =
            crate::FloatingWindowSpec::drag_proxy_ghost("Drag Proxy", 200, 48, (720, 170)).build();
        coord.register_headless_floating_window(ghost_id, ghost_cfg);

        assert_eq!(coord.all_window_geometries().len(), 3);
        assert_eq!(coord.window_at_screen_pos(200, 150), Some(win_a));
        assert_eq!(coord.window_at_screen_pos(750, 180), Some(win_b));
        assert_eq!(coord.window_at_screen_pos(550, 180), None);

        let rt_a = &coord.registry().get(win_a).unwrap().runtime;
        assert_eq!(rt_a.outer_position(), (100, 50));
        assert_eq!(rt_a.outer_bounds(), ScreenRect::new(100, 50, 400, 300));
        assert_eq!(rt_a.all_window_geometries().len(), 3);
        assert_eq!(rt_a.window_at_screen_pos(750, 180), Some(win_b));
        assert_eq!(rt_a.context().window_at_screen_pos(200, 150), Some(win_a));
    }

    #[test]
    fn standard_window_runtime_always_on_top_toggle_and_wayland_degradation() {
        let primary_cfg = WindowConfig::default().with_title("Standard");
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
        coord.register_headless_window(WindowId(1), primary_cfg);
        assert_eq!(coord.window_role(WindowId(1)), Some(WindowRole::Standard));
        assert!(
            !coord
                .registry()
                .get(WindowId(1))
                .unwrap()
                .runtime
                .is_always_on_top()
        );

        // Toggle standard window topmost via SetWindowAlwaysOnTop.
        coord
            .registry_mut()
            .get_mut(WindowId(1))
            .unwrap()
            .runtime
            .set_window_always_on_top(WindowId(1), true);
        assert!(coord.route_window_commands(WindowId(1)).is_empty());
        assert!(
            coord
                .registry()
                .get(WindowId(1))
                .unwrap()
                .runtime
                .context()
                .is_always_on_top()
        );

        // Toggle back off via SetAlwaysOnTop on the current window.
        coord
            .registry_mut()
            .get_mut(WindowId(1))
            .unwrap()
            .runtime
            .set_always_on_top(false);
        assert!(coord.route_window_commands(WindowId(1)).is_empty());
        assert!(
            !coord
                .registry()
                .get(WindowId(1))
                .unwrap()
                .runtime
                .context()
                .is_always_on_top()
        );

        // On Wayland xdg_toplevel fallback, supports_topmost is false so state degrades safely.
        coord.set_headless_capabilities(FloatingWindowCapabilities::wayland_xdg_fallback());
        coord
            .registry_mut()
            .get_mut(WindowId(1))
            .unwrap()
            .runtime
            .set_window_always_on_top(WindowId(1), true);
        assert!(coord.route_window_commands(WindowId(1)).is_empty());
        assert!(
            !coord
                .registry()
                .get(WindowId(1))
                .unwrap()
                .runtime
                .context()
                .is_always_on_top()
        );
    }

    #[test]
    fn on_before_render_triggers_for_primary_secondary_and_floating_windows_with_asset_upload() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let primary_cfg = WindowConfig::default().with_title("Primary");
        let secondary_cfg = WindowConfig::default().with_title("Secondary");
        let ghost_cfg = WindowConfig::default()
            .with_title("Ghost")
            .with_role(WindowRole::Ghost);

        let log: Rc<RefCell<Vec<(WindowId, u32)>>> = Rc::new(RefCell::new(Vec::new()));
        let uploaded_handles: Rc<RefCell<Vec<(WindowId, ExternalTextureHandle)>>> =
            Rc::new(RefCell::new(Vec::new()));

        let log_ref = Rc::clone(&log);
        let handles_ref = Rc::clone(&uploaded_handles);

        let config = MultiWindowConfig::<TaggedApp>::with_host(
            crate::host_capabilities::HostProfile::DesktopApp,
            primary_cfg.clone(),
        )
        .with_on_before_render(move |id, runtime| {
            let mut entries = log_ref.borrow_mut();
            let seq = entries.len() as u32 + 1;
            entries.push((id, seq));
            let handle =
                runtime
                    .asset_hub_mut()
                    .upload_external_rgba8(2, 2, true, vec![255u8; 2 * 2 * 4]);
            handles_ref.borrow_mut().push((id, handle));
            DirtyFlags::PAINT
        });
        assert!(config.on_before_render.is_some());

        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        coord.on_before_render = config.on_before_render;

        coord.register_headless_window(WindowId(1), primary_cfg);
        coord.register_headless_window(WindowId(2), secondary_cfg);
        coord.register_headless_floating_window(WindowId(3), ghost_cfg);

        // 主窗口、标准副窗与无焦点浮动窗口均在帧构建前触发钩子；
        // `step_headless_frame` 走逻辑帧并将外部纹理上传暂存至后续真实渲染帧 `runtime.frame(0.0)` 排空。
        for expected_id in [WindowId(1), WindowId(2), WindowId(3)] {
            let (hook_dirty, report) = coord
                .step_headless_frame(expected_id, 1.0 / 60.0)
                .expect("active window should step headless frame");
            assert_eq!(hook_dirty, DirtyFlags::PAINT);
            assert!(report.dirty.contains(DirtyFlags::PAINT));
            assert!(
                report.external_texture_ops.is_empty(),
                "headless logic frame should defer external texture ops for {expected_id:?}"
            );
            let render_report = coord
                .registry_mut()
                .get_mut(expected_id)
                .expect("registered window context")
                .runtime
                .frame(0.0);
            assert!(
                render_report.external_texture_ops.iter().any(|op| matches!(
                    op,
                    ExternalTextureOp::Upload {
                        width: 2,
                        height: 2,
                        ..
                    }
                )),
                "expected deferred external texture upload op on render frame for {expected_id:?}"
            );
        }

        assert_eq!(
            *log.borrow(),
            vec![(WindowId(1), 1), (WindowId(2), 2), (WindowId(3), 3)]
        );
        assert_eq!(uploaded_handles.borrow().len(), 3);
    }

    #[test]
    fn on_before_render_propagates_dirty_flags_and_skips_suspended_windows() {
        use std::cell::Cell;
        use std::rc::Rc;

        let cfg = WindowConfig::default().with_title("DirtyCheck");
        let calls = Rc::new(Cell::new(0u32));
        let calls_ref = Rc::clone(&calls);

        let mut coord =
            MultiWindowCoordinator::new(cfg.clone(), |id: WindowId, _: &WindowConfig| TaggedApp {
                window_id: id,
                events: Vec::new(),
            })
            .with_on_before_render(move |id, _runtime| {
                calls_ref.set(calls_ref.get() + 1);
                if id == WindowId(1) {
                    DirtyFlags::NONE
                } else {
                    DirtyFlags::LAYOUT
                }
            });

        coord.register_headless_window(WindowId(1), cfg.clone());
        coord.register_headless_window(WindowId(2), cfg);

        // 先消费首帧初始化重建，使窗口进入干净空闲态。
        let _ = coord.step_headless_frame(WindowId(1), 1.0 / 60.0).unwrap();
        let (dirty_win1, report_win1) = coord.step_headless_frame(WindowId(1), 1.0 / 60.0).unwrap();
        assert_eq!(dirty_win1, DirtyFlags::NONE);
        assert_eq!(report_win1.dirty, DirtyFlags::NONE);

        let (dirty_win2, report_win2) = coord.step_headless_frame(WindowId(2), 1.0 / 60.0).unwrap();
        assert_eq!(dirty_win2, DirtyFlags::LAYOUT);
        assert!(report_win2.dirty.contains(DirtyFlags::LAYOUT));

        // 窗口 2 进入最小化暂停态后，不再触发渲染前钩子。
        let before_suspended_calls = calls.get();
        coord
            .registry_mut()
            .get_mut(WindowId(2))
            .unwrap()
            .set_pacer_minimized(true);
        assert!(coord.step_headless_frame(WindowId(2), 1.0 / 60.0).is_none());
        assert_eq!(calls.get(), before_suspended_calls);
    }

    #[test]
    fn multi_window_without_on_before_render_preserves_default_behavior() {
        let cfg = WindowConfig::default().with_title("DefaultNoHook");
        let config = MultiWindowConfig::<TaggedApp>::with_host(
            crate::host_capabilities::HostProfile::DesktopApp,
            cfg.clone(),
        );
        assert!(config.on_before_render.is_none());

        let mut coord =
            MultiWindowCoordinator::new(cfg.clone(), |id: WindowId, _: &WindowConfig| TaggedApp {
                window_id: id,
                events: Vec::new(),
            });
        coord.register_headless_window(WindowId(1), cfg);

        let (dirty, report) = coord
            .step_headless_frame(WindowId(1), 1.0 / 60.0)
            .expect("window should render normally without hook");
        assert_eq!(dirty, DirtyFlags::NONE);
        assert!(report.external_texture_ops.is_empty());
    }

    #[test]
    fn multi_window_close_requested_interception_and_moved_normal_bounds() {
        struct GuardedApp {
            allow_close: bool,
            moved: Vec<(i32, i32)>,
        }

        impl Application for GuardedApp {
            type State = ();

            fn init(&mut self, _: &mut AppContext) {}

            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: crate::AppEvent,
                ctx: &mut crate::AppContext,
            ) -> crate::EventOutcome {
                match event {
                    crate::AppEvent::Custom { id: 1, .. } => {
                        self.allow_close = true;
                        crate::EventOutcome::new(crate::DirtyFlags::NONE)
                    }
                    crate::AppEvent::CloseRequested => {
                        if self.allow_close {
                            ctx.close_window(ctx.window_id());
                            crate::EventOutcome::new(crate::DirtyFlags::PAINT)
                        } else {
                            crate::EventOutcome::stopping(crate::DirtyFlags::PAINT)
                        }
                    }
                    crate::AppEvent::Moved { x, y } => {
                        self.moved.push((x, y));
                        crate::EventOutcome::new(crate::DirtyFlags::PAINT)
                    }
                    _ => crate::EventOutcome::new(crate::DirtyFlags::NONE),
                }
            }

            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let mut main_cfg = WindowConfig::default().with_title("Main");
        main_cfg.width = 900;
        main_cfg.height = 640;
        let mut coord =
            MultiWindowCoordinator::new(main_cfg.clone(), |_: WindowId, _: &WindowConfig| {
                GuardedApp {
                    allow_close: false,
                    moved: Vec::new(),
                }
            });
        let main_id = WindowId(1);
        coord.register_headless_window(main_id, main_cfg);

        // 拖动窗口并记录非最大化普通矩形。
        coord.dispatch_window_moved(main_id, 150, 90);
        coord.dispatch_window_moved(main_id, 150, 90);
        let ctx = coord.registry().get(main_id).unwrap();
        assert_eq!(ctx.runtime.app().moved, vec![(150, 90)]);
        assert_eq!(
            ctx.normal_bounds(),
            Some(unbound_platform::ScreenRect::new(150, 90, 900, 640))
        );

        // 模拟最大化后再次移动：normal_bounds 保持最大化前的普通尺寸与位置。
        coord
            .registry_mut()
            .get_mut(main_id)
            .unwrap()
            .runtime
            .context_mut()
            .window_maximized = true;
        coord.dispatch_window_moved(main_id, 0, 0);
        let ctx = coord.registry().get(main_id).unwrap();
        assert_eq!(
            ctx.normal_bounds(),
            Some(unbound_platform::ScreenRect::new(150, 90, 900, 640))
        );

        // 拦截关闭：窗口保持存活且无待关闭请求。
        assert!(!coord.dispatch_close_requested(main_id));
        assert!(coord.registry().get(main_id).is_some());
        assert!(coord.take_window_close_requests().is_empty());

        // 放行关闭：窗口被移除并产生待关闭请求。
        let _ = coord
            .registry_mut()
            .get_mut(main_id)
            .unwrap()
            .runtime
            .dispatch(crate::AppEvent::Custom {
                id: 1,
                payload: String::new(),
            });
        assert!(coord.dispatch_close_requested(main_id));
        assert!(coord.registry().get(main_id).is_none());
        assert_eq!(coord.take_window_close_requests(), vec![main_id]);
    }

    #[test]
    fn sleeping_ghost_window_cross_window_sync_drains_via_take_pending_floating_syncs() {
        struct SyncTestApp {
            events: Vec<crate::AppEvent>,
        }
        impl Application for SyncTestApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: crate::AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                self.events.push(event);
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let main_cfg = WindowConfig::default();
        let mut coord =
            MultiWindowCoordinator::new(main_cfg.clone(), |_: WindowId, _: &WindowConfig| {
                SyncTestApp { events: Vec::new() }
            });
        let main_id = WindowId(1);
        let ghost_id = WindowId(2);
        coord.register_headless_window(main_id, main_cfg);

        let mut ghost_cfg = WindowConfig::default().with_role(WindowRole::Ghost);
        ghost_cfg.visible = false;
        coord.register_headless_window(ghost_id, ghost_cfg);

        // 主窗发出定位 + 唤醒指令：目标为休眠中的 Ghost 窗。
        let target_rect = unbound_platform::ScreenRect::new(120, 80, 320, 200);
        {
            let main_ctx = coord.registry_mut().get_mut(main_id).unwrap();
            main_ctx
                .runtime
                .context_mut()
                .set_window_outer_rect(ghost_id, target_rect);
            main_ctx
                .runtime
                .context_mut()
                .set_window_visible_no_activate(ghost_id, true);
        }
        assert!(coord.route_window_commands(main_id).is_empty());

        let syncs = coord.take_pending_floating_syncs();
        assert_eq!(syncs.len(), 1);
        assert_eq!(syncs[0].0, ghost_id);
        assert_eq!(syncs[0].1.visible, Some(true));
        if coord
            .floating_host
            .capabilities()
            .supports_global_positioning
        {
            assert_eq!(syncs[0].1.outer_rect, Some(target_rect));
        } else {
            assert_eq!(syncs[0].1.outer_rect, None);
        }
        assert!(coord.take_pending_floating_syncs().is_empty());
    }

    #[test]
    fn open_floating_window_with_tag_notifies_requester_on_create_and_close() {
        struct TagTestApp {
            events: Vec<crate::AppEvent>,
        }
        impl Application for TagTestApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: crate::AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                self.events.push(event);
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let main_cfg = WindowConfig::default();
        let mut coord =
            MultiWindowCoordinator::new(main_cfg.clone(), |_: WindowId, _: &WindowConfig| {
                TagTestApp { events: Vec::new() }
            });
        let main_id = WindowId(1);
        coord.register_headless_window(main_id, main_cfg);

        let ghost_cfg = WindowConfig::default().with_role(WindowRole::Ghost);
        coord
            .registry_mut()
            .get_mut(main_id)
            .unwrap()
            .runtime
            .context_mut()
            .open_floating_window_with_tag(ghost_cfg, None, 42);
        assert!(coord.route_window_commands(main_id).is_empty());

        let req_cfg = coord
            .take_window_request()
            .expect("pending floating request");
        assert_eq!(req_cfg.role, WindowRole::Ghost);
        let req = coord.pending_created_configs.pop_front().unwrap();
        let ghost_id = WindowId(99);
        coord.register_headless_window(ghost_id, req.config);
        if let Some((requester_id, tag)) = req.floating_origin {
            coord.floating_window_owners.insert(ghost_id, requester_id);
            let _ = coord
                .registry_mut()
                .get_mut(requester_id)
                .unwrap()
                .runtime
                .dispatch(crate::AppEvent::FloatingWindowCreated { tag, id: ghost_id });
        }

        assert!(coord.close_window(ghost_id));
        let events = &coord.registry().get(main_id).unwrap().runtime.app().events;
        assert!(events.contains(&crate::AppEvent::FloatingWindowCreated {
            tag: 42,
            id: ghost_id,
        }));
        assert!(events.contains(&crate::AppEvent::FloatingWindowClosed { id: ghost_id }));
    }

    #[test]
    fn waking_sleeping_ghost_unsuspends_pacer_and_marks_dirty_all() {
        struct WakeApp;
        impl Application for WakeApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: crate::AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let main_cfg = WindowConfig::default();
        let mut coord =
            MultiWindowCoordinator::new(main_cfg.clone(), |_: WindowId, _: &WindowConfig| WakeApp);
        let main_id = WindowId(1);
        let ghost_id = WindowId(2);
        coord.register_headless_window(main_id, main_cfg);

        let mut ghost_cfg = WindowConfig::default().with_role(WindowRole::Ghost);
        ghost_cfg.visible = false;
        coord.register_headless_window(ghost_id, ghost_cfg);

        // 模拟幽灵窗休眠态（不可见且已清理脏标记）。
        {
            let ghost_ctx = coord.registry_mut().get_mut(ghost_id).unwrap();
            ghost_ctx.set_pacer_visible(false);
            ghost_ctx.set_pacer_occluded(true);
            let _ = ghost_ctx.runtime.frame(0.0);
            assert!(ghost_ctx.is_suspended());
            assert_eq!(ghost_ctx.runtime.dirty(), DirtyFlags::NONE);
        }

        // 主窗跨窗唤醒幽灵窗。
        coord
            .registry_mut()
            .get_mut(main_id)
            .unwrap()
            .runtime
            .context_mut()
            .set_window_visible_no_activate(ghost_id, true);
        assert!(coord.route_window_commands(main_id).is_empty());

        let ghost_ctx = coord.registry().get(ghost_id).unwrap();
        assert!(!ghost_ctx.is_suspended());
        assert_eq!(ghost_ctx.runtime.dirty(), DirtyFlags::ALL);
    }

    #[test]
    fn open_floating_window_hidpi_placement_does_not_double_scale() {
        struct HiDpiApp;
        impl Application for HiDpiApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: crate::AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let main_cfg = WindowConfig::default();
        let mut coord =
            MultiWindowCoordinator::new(main_cfg.clone(), |_: WindowId, _: &WindowConfig| HiDpiApp);
        let main_id = WindowId(1);
        coord.register_headless_window(main_id, main_cfg);
        coord.set_headless_work_areas(vec![unbound_platform::MonitorWorkArea {
            monitor_bounds: unbound_platform::ScreenRect::new(0, 0, 2560, 1440),
            work_area: unbound_platform::ScreenRect::new(0, 0, 2560, 1400),
            scale_factor: 1.5,
            is_primary: true,
        }]);

        let ghost_cfg = WindowConfig::default().ghost();
        let placement = unbound_platform::FloatingPlacementStrategy::CursorMonitorAvoid {
            cursor: (600, 500),
            size: (450, 300),
            offset: (16, 16),
        };
        coord
            .registry_mut()
            .get_mut(main_id)
            .unwrap()
            .runtime
            .context_mut()
            .open_floating_window_with_tag(ghost_cfg, Some(placement), 7);
        assert!(coord.route_window_commands(main_id).is_empty());

        let req_cfg = coord
            .take_window_request()
            .expect("pending ghost window request");
        // 物理 450x300 在 1.5x DPI 下应换算为逻辑 300x200，经 resolve_window_placement 乘以 1.5 还原为 450x300。
        assert_eq!(req_cfg.width, 300);
        assert_eq!(req_cfg.height, 200);
        let resolved =
            unbound_platform::resolve_window_placement(&req_cfg, (0, 0, 2560, 1400), 1.5);
        assert_eq!(resolved.width, 450);
        assert_eq!(resolved.height, 300);
    }

    #[test]
    fn ghost_purpose_physically_isolates_multiple_ghosts_in_coordinator() {
        struct IsolationApp;
        impl crate::Application for IsolationApp {
            type State = ();
            fn init(&mut self, _: &mut crate::AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: crate::AppEvent,
                _: &mut crate::AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let main_cfg = WindowConfig::default();
        let mut coord =
            MultiWindowCoordinator::new(main_cfg.clone(), |_: WindowId, _: &WindowConfig| {
                IsolationApp
            });
        let main_id = WindowId(1);
        coord.register_headless_window(main_id, main_cfg);

        // 先发起一个跨屏拖拽代理请求（此时处于 spawn_pending 状态，标题为 "Shared Title"）
        let proxy_rect = ScreenRect::new(600, 300, 200, 48);
        coord.sync_drag_proxy_ghost_state(main_id, "Shared Title", proxy_rect, true);
        assert!(coord.drag_proxy_ghost().is_some_and(|p| p.spawn_pending));

        // 同时向待创建队列推入一个同名但用途为 Custom(42) 的幽灵窗请求
        let custom_queued_cfg = WindowConfig::default()
            .with_title("Shared Title")
            .with_size(320, 180)
            .ghost_with_purpose(GhostPurpose::Custom(42));
        coord
            .registry_mut()
            .get_mut(main_id)
            .unwrap()
            .runtime
            .context_mut()
            .open_floating_window(custom_queued_cfg, None);
        assert!(coord.route_window_commands(main_id).is_empty());

        // 注册 TearOutPreview 与 Custom(7) 幽灵窗：绝不能被 pending 的 DragProxy 劫持位置或可见性
        let tear_id = WindowId(10);
        let mut tear_cfg = WindowConfig::default()
            .with_title("Tear Out Preview")
            .with_size(400, 260)
            .at_physical(100, 120)
            .ghost_with_purpose(GhostPurpose::Custom(99));
        tear_cfg.visible = false;
        coord.register_headless_window(tear_id, tear_cfg);

        let custom_id = WindowId(11);
        let mut custom_cfg = WindowConfig::default()
            .with_title("Custom Ghost")
            .with_size(240, 140)
            .at_physical(20, 40)
            .ghost_with_purpose(GhostPurpose::Custom(7));
        custom_cfg.visible = true;
        coord.register_headless_window(custom_id, custom_cfg);

        assert!(coord.drag_proxy_ghost().is_some_and(|p| p.spawn_pending));
        assert_eq!(coord.drag_proxy_ghost().and_then(|p| p.window_id), None);
        assert_eq!(
            coord.window_outer_rect(tear_id),
            Some(ScreenRect::new(100, 120, 400, 260))
        );
        assert_eq!(coord.window_visible(tear_id), Some(false));
        assert_eq!(
            coord.window_outer_rect(custom_id),
            Some(ScreenRect::new(20, 40, 240, 140))
        );
        assert_eq!(coord.window_visible(custom_id), Some(true));
        assert_eq!(coord.ghost_purpose(tear_id), Some(GhostPurpose::Custom(99)));
        assert_eq!(
            coord.ghost_purpose(custom_id),
            Some(GhostPurpose::Custom(7))
        );
        assert_eq!(
            coord.ghosts_by_purpose(GhostPurpose::Custom(99)),
            vec![tear_id]
        );
        assert_eq!(
            coord.ghosts_by_purpose(GhostPurpose::Custom(7)),
            vec![custom_id]
        );

        // 关闭尚未创建的 DragProxy 仅应丢弃 DragProxy 请求，保留同名 Custom(42) 排队请求
        coord.close_drag_proxy_ghost_window();
        assert!(coord.drag_proxy_ghost().is_none());
        let remaining_req = coord
            .take_window_request()
            .expect("custom ghost request must not be dropped by drag proxy close");
        assert_eq!(
            remaining_req.floating_policy.ghost_purpose,
            Some(GhostPurpose::Custom(42))
        );
        assert!(coord.take_window_request().is_none());
    }

    #[test]
    fn multi_window_coordinator_fullscreen_command_and_live_sync() {
        struct FullscreenApp;
        impl crate::Application for FullscreenApp {
            type State = ();
            fn init(&mut self, _: &mut crate::AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: crate::AppEvent,
                _: &mut crate::AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let main_cfg = WindowConfig::default();
        let mut coord =
            MultiWindowCoordinator::new(main_cfg.clone(), |_: WindowId, _: &WindowConfig| {
                FullscreenApp
            });
        let win1 = WindowId(1);
        let win2 = WindowId(2);
        coord.register_headless_window(win1, main_cfg.clone());
        coord.register_headless_window(win2, main_cfg);

        assert!(!coord.is_fullscreen(win1));
        assert!(!coord.is_fullscreen(win2));

        // 窗口 1 通过 WindowCommand::SetFullscreen(true) 切入全屏
        coord
            .registry_mut()
            .get_mut(win1)
            .unwrap()
            .runtime
            .set_fullscreen(true);
        assert!(coord.route_window_commands(win1).is_empty());
        assert!(coord.is_fullscreen(win1));
        assert!(!coord.is_fullscreen(win2));

        let syncs = coord.take_pending_floating_syncs();
        assert_eq!(syncs.len(), 1);
        assert_eq!(syncs[0].0, win1);
        assert_eq!(syncs[0].1.fullscreen, Some(true));

        // 窗口 1 定向命令窗口 2 进入全屏，随后退出窗口 1 全屏
        coord
            .registry_mut()
            .get_mut(win1)
            .unwrap()
            .runtime
            .set_window_fullscreen(win2, true);
        assert!(coord.route_window_commands(win1).is_empty());
        assert!(coord.is_fullscreen(win2));

        assert!(coord.set_fullscreen(win1, false));
        assert!(!coord.is_fullscreen(win1));
        assert!(coord.is_fullscreen(win2));
        let syncs_after = coord.take_pending_floating_syncs();
        assert!(
            syncs_after
                .iter()
                .any(|(id, s)| *id == win1 && s.fullscreen == Some(false))
        );
        assert!(
            syncs_after
                .iter()
                .any(|(id, s)| *id == win2 && s.fullscreen == Some(true))
        );
    }

    #[test]
    fn ghost_purpose_and_window_config_builders_remain_backward_compatible() {
        assert_eq!(GhostPurpose::default(), GhostPurpose::Custom(0));

        let default_cfg = WindowConfig::default();
        assert_eq!(default_cfg.ghost_purpose, None);
        assert_eq!(default_cfg.launch_token, None);

        let tok_a = WindowLaunchToken::next();
        let tok_b = WindowLaunchToken::next();
        assert!(tok_a.raw() > 0);
        assert!(tok_b.raw() > tok_a.raw());

        let custom_cfg = WindowConfig::default()
            .ghost()
            .with_title("Custom Ghost")
            .with_ghost_purpose(GhostPurpose::Custom(99))
            .with_launch_token(tok_a);
        assert_eq!(custom_cfg.role, WindowRole::Ghost);
        assert_eq!(custom_cfg.ghost_purpose, Some(GhostPurpose::Custom(99)));
        assert_eq!(custom_cfg.launch_token, Some(tok_a));
    }

    #[test]
    fn concurrent_ghost_windows_across_purposes_never_cross_bind() {
        let primary_cfg = WindowConfig::default().with_title("Main");
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
        let main_id = WindowId(1);
        coord.register_headless_window(main_id, primary_cfg);

        // 同时并发入队三类幽灵窗：DragProxy、TearOutPreview 与 Custom(77)。
        coord.sync_drag_proxy_ghost_state_with_purpose(
            main_id,
            "Tab Proxy",
            ScreenRect::new(120, 140, 220, 48),
            true,
            GhostPurpose::DragProxy,
        );
        let drag_proxy_token = coord
            .drag_proxy_ghost()
            .and_then(|p| p.launch_token)
            .expect("drag proxy must allocate a launch token");

        let tear_preview_token = coord.allocate_launch_token();
        let tear_preview_cfg = WindowConfig::default()
            .ghost()
            .with_title("Tear Out Preview")
            .with_ghost_purpose(GhostPurpose::Custom(99))
            .with_launch_token(tear_preview_token);
        coord.queue_window(tear_preview_cfg);

        let custom_token = coord.allocate_launch_token();
        let custom_cfg = WindowConfig::default()
            .ghost()
            .with_title("Custom Overlay")
            .with_ghost_purpose(GhostPurpose::Custom(77))
            .with_launch_token(custom_token);
        coord.queue_window(custom_cfg);

        // 依次取出三个建窗请求，但故意按 Custom -> TearOutPreview -> DragProxy 的乱序完成原生创建。
        let req_drag = coord
            .take_window_request()
            .expect("drag proxy request should be queued");
        let req_tear = coord
            .take_window_request()
            .expect("tear out preview request should be queued");
        let req_custom = coord
            .take_window_request()
            .expect("custom ghost request should be queued");
        assert_eq!(req_drag.ghost_purpose, Some(GhostPurpose::DragProxy));
        assert_eq!(req_drag.launch_token, Some(drag_proxy_token));
        assert_eq!(req_tear.ghost_purpose, Some(GhostPurpose::Custom(99)));
        assert_eq!(req_tear.launch_token, Some(tear_preview_token));
        assert_eq!(req_custom.ghost_purpose, Some(GhostPurpose::Custom(77)));
        assert_eq!(req_custom.launch_token, Some(custom_token));

        let custom_id = WindowId(301);
        coord.register_headless_window(custom_id, req_custom);
        assert!(
            coord
                .drag_proxy_ghost()
                .is_some_and(|p| p.window_id.is_none() && p.spawn_pending),
            "custom ghost completion must never bind to pending drag proxy"
        );

        let tear_id = WindowId(302);
        coord.register_headless_window(tear_id, req_tear);
        assert!(
            coord
                .drag_proxy_ghost()
                .is_some_and(|p| p.window_id.is_none() && p.spawn_pending),
            "different launch token tear-out preview must not hijack drag proxy binding"
        );

        let drag_id = WindowId(303);
        coord.register_headless_window(drag_id, req_drag);
        assert_eq!(
            coord.drag_proxy_ghost().and_then(|p| p.window_id),
            Some(drag_id)
        );
        assert_eq!(
            coord
                .registry()
                .get(custom_id)
                .unwrap()
                .config
                .ghost_purpose,
            Some(GhostPurpose::Custom(77))
        );
        assert_eq!(
            coord.registry().get(tear_id).unwrap().config.ghost_purpose,
            Some(GhostPurpose::Custom(99))
        );
        assert_eq!(
            coord.registry().get(drag_id).unwrap().config.ghost_purpose,
            Some(GhostPurpose::DragProxy)
        );
    }

    #[test]
    fn drag_proxy_reuse_updates_title_purpose_and_geometry_while_pending_and_live() {
        let primary_cfg = WindowConfig::default().with_title("Main");
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
        let main_id = WindowId(1);
        coord.register_headless_window(main_id, primary_cfg);

        // 首次触发：以 DragProxy 入队，尚未取出。
        coord.sync_drag_proxy_ghost_state_with_purpose(
            main_id,
            "Initial Tab",
            ScreenRect::new(100, 100, 200, 44),
            true,
            GhostPurpose::DragProxy,
        );

        // 在尚处 pending_windows 期间再次更新 DragProxy 标题与新几何。
        let pending_rect = ScreenRect::new(260, 180, 260, 56);
        coord.sync_drag_proxy_ghost_state_with_purpose(
            main_id,
            "Detached Pane Preview",
            pending_rect,
            true,
            GhostPurpose::DragProxy,
        );
        let state = coord.drag_proxy_ghost().expect("drag proxy state exists");
        assert_eq!(state.title, "Detached Pane Preview");
        assert_eq!(state.purpose, GhostPurpose::DragProxy);
        assert_eq!(state.outer_rect, pending_rect);

        let req_cfg = coord
            .take_window_request()
            .expect("pending drag proxy config");
        assert_eq!(req_cfg.title, "Detached Pane Preview");
        assert_eq!(req_cfg.ghost_purpose, Some(GhostPurpose::DragProxy));
        assert_eq!(req_cfg.width, 260);
        assert_eq!(req_cfg.height, 56);
        assert_eq!(
            req_cfg.position,
            WindowPosition::Physical { x: 260, y: 180 }
        );

        // 绑定原生窗口后再次复用更新：标题、用途、几何与可见性均同步刷新。
        let proxy_id = WindowId(401);
        coord.register_headless_window(proxy_id, req_cfg);
        assert_eq!(
            coord.drag_proxy_ghost().and_then(|p| p.window_id),
            Some(proxy_id)
        );

        let live_rect = ScreenRect::new(420, 310, 240, 50);
        coord.sync_drag_proxy_ghost_state_with_purpose(
            main_id,
            "Reused Proxy Title",
            live_rect,
            false,
            GhostPurpose::DragProxy,
        );
        let live_state = coord.drag_proxy_ghost().expect("live drag proxy state");
        assert_eq!(live_state.title, "Reused Proxy Title");
        assert_eq!(live_state.purpose, GhostPurpose::DragProxy);
        assert_eq!(live_state.outer_rect, live_rect);
        assert!(!live_state.visible);

        let proxy_ctx = coord
            .registry()
            .get(proxy_id)
            .expect("proxy window context");
        assert_eq!(proxy_ctx.config.title, "Reused Proxy Title");
        assert_eq!(
            proxy_ctx.config.ghost_purpose,
            Some(GhostPurpose::DragProxy)
        );
        assert_eq!(proxy_ctx.outer_bounds(), live_rect);
        assert_eq!(coord.window_visible(proxy_id), Some(false));
    }

    #[test]
    fn window_launch_token_pairs_concurrent_windows_out_of_order() {
        let primary_cfg = WindowConfig::default().with_title("Main");
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        let main_id = WindowId(1);
        coord.register_headless_window(main_id, primary_cfg);

        let tok_a = coord.allocate_launch_token();
        let tok_b = coord.allocate_launch_token();
        let tok_c = coord.allocate_launch_token();

        coord.queue_window(
            WindowConfig::default()
                .ghost()
                .with_title("Ghost A")
                .with_ghost_purpose(GhostPurpose::DragProxy)
                .with_launch_token(tok_a),
        );
        coord.queue_window(
            WindowConfig::default()
                .ghost()
                .with_title("Ghost B")
                .with_ghost_purpose(GhostPurpose::Custom(99))
                .with_launch_token(tok_b),
        );
        coord.queue_window(
            WindowConfig::default()
                .ghost()
                .with_title("Ghost C")
                .with_ghost_purpose(GhostPurpose::Custom(505))
                .with_launch_token(tok_c),
        );

        // 按 B -> C -> A 乱序出队并配对注册。
        let cfg_b = coord
            .take_pending_window_by_token(tok_b)
            .expect("token B must match pending window");
        let cfg_c = coord
            .take_pending_window_by_token(tok_c)
            .expect("token C must match pending window");
        let cfg_a = coord
            .take_pending_window_by_token(tok_a)
            .expect("token A must match pending window");
        assert_eq!(cfg_b.title, "Ghost B");
        assert_eq!(cfg_c.title, "Ghost C");
        assert_eq!(cfg_a.title, "Ghost A");

        let matched_c = coord
            .register_headless_window_by_token(WindowId(503), tok_c)
            .expect("token C must match created config");
        let matched_a = coord
            .register_headless_window_by_token(WindowId(501), tok_a)
            .expect("token A must match created config");
        let matched_b = coord
            .register_headless_window_by_token(WindowId(502), tok_b)
            .expect("token B must match created config");

        assert_eq!(matched_a.ghost_purpose, Some(GhostPurpose::DragProxy));
        assert_eq!(matched_b.ghost_purpose, Some(GhostPurpose::Custom(99)));
        assert_eq!(matched_c.ghost_purpose, Some(GhostPurpose::Custom(505)));
        assert!(coord.take_created_config_by_token(tok_a).is_none());
        assert_eq!(
            coord.registry().get(WindowId(503)).unwrap().config.title,
            "Ghost C"
        );
    }

    #[test]
    fn deferred_window_close_drains_outside_callback_and_acquire_strategy_defaults_on_demand() {
        let primary_cfg = WindowConfig::default().with_title("Main");
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        assert_eq!(
            coord.window_acquire_strategy(),
            WindowAcquireStrategy::OnDemand
        );
        coord.set_window_acquire_strategy(WindowAcquireStrategy::Pooled);
        assert_eq!(
            coord.window_acquire_strategy(),
            WindowAcquireStrategy::Pooled
        );
        coord.set_window_acquire_strategy(WindowAcquireStrategy::OnDemand);

        let main_id = WindowId(1);
        let aux_id = WindowId(2);
        coord.register_headless_window(main_id, primary_cfg);
        coord.register_headless_window(aux_id, WindowConfig::default().with_title("Aux Pane"));
        assert_eq!(coord.registry().len(), 2);

        // 预约帧尾销毁（支持去重，且不会在预约瞬间销毁窗口）。
        assert!(coord.schedule_deferred_window_close(aux_id));
        assert!(!coord.schedule_deferred_window_close(aux_id));
        assert!(coord.has_deferred_window_closes());
        assert_eq!(coord.deferred_window_close_count(), 1);
        assert!(coord.registry().get(aux_id).is_some());

        // 帧尾排空后安全销毁被抽空的副窗，同时主窗保持存活。
        let closed = coord.drain_deferred_window_closes();
        assert_eq!(closed, vec![aux_id]);
        assert!(!coord.has_deferred_window_closes());
        assert_eq!(coord.deferred_window_close_count(), 0);
        assert!(coord.registry().get(aux_id).is_none());
        assert!(coord.registry().get(main_id).is_some());
        assert_eq!(coord.take_window_close_requests(), vec![aux_id]);

        // 再次排空与预约不存在窗口均为幂等安全操作。
        assert!(coord.drain_deferred_window_closes().is_empty());
        assert!(coord.schedule_deferred_window_close(WindowId(999)));
        assert!(coord.drain_deferred_window_closes().is_empty());
    }

    #[test]
    fn multi_window_minimized_occluded_and_visibility_restore_force_full_rebuild() {
        let primary_cfg = WindowConfig::default().with_title("Primary");
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        coord.register_headless_window(WindowId(1), primary_cfg);
        let ctx = coord.registry_mut().get_mut(WindowId(1)).unwrap();
        let mut pacer = FramePacer::at_60_hz();
        pacer.set_throttle_policy(RenderThrottlePolicy::default());

        let _ = ctx.runtime.frame(0.0);
        ctx.frame_dropped = false;
        ctx.swapchain_dirty = false;
        assert!(!ctx.runtime.needs_full_rebuild());

        // 1. 最小化后直接还原（无中间节流 tick）：必须触发全量重建与交换链重建
        assert!(!ctx.apply_minimized_event(&mut pacer, true));
        assert!(ctx.was_suspended);
        assert!(ctx.apply_minimized_event(&mut pacer, false));
        assert!(!ctx.was_suspended);
        assert!(ctx.frame_dropped);
        assert!(ctx.swapchain_dirty);
        assert_eq!(ctx.runtime.dirty(), DirtyFlags::ALL);
        assert!(ctx.runtime.needs_full_rebuild());

        // 2. 遮挡后直接解除：必须触发全量重建
        let _ = ctx.runtime.frame(0.0);
        ctx.frame_dropped = false;
        ctx.swapchain_dirty = false;
        assert!(!ctx.apply_occluded_event(&mut pacer, true));
        assert!(ctx.was_suspended);
        assert!(ctx.apply_occluded_event(&mut pacer, false));
        assert!(!ctx.was_suspended);
        assert!(ctx.frame_dropped);
        assert_eq!(ctx.runtime.dirty(), DirtyFlags::ALL);
        assert!(ctx.runtime.needs_full_rebuild());

        // 3. 隐藏后恢复可见：必须触发全量重建与交换链重建
        let _ = ctx.runtime.frame(0.0);
        ctx.frame_dropped = false;
        ctx.swapchain_dirty = false;
        assert!(!ctx.apply_visibility_changed_event(&mut pacer, false));
        assert!(ctx.was_suspended);
        assert!(ctx.apply_visibility_changed_event(&mut pacer, true));
        assert!(!ctx.was_suspended);
        assert!(ctx.frame_dropped);
        assert!(ctx.swapchain_dirty);
        assert_eq!(ctx.runtime.dirty(), DirtyFlags::ALL);
        assert!(ctx.runtime.needs_full_rebuild());
    }

    #[test]
    fn multi_window_dispatches_system_session_and_minimized_events_consistently() {
        struct SessionWindowApp {
            events: Vec<AppEvent>,
        }

        impl Application for SessionWindowApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), event: AppEvent, _: &mut AppContext) -> EventOutcome {
                match event {
                    AppEvent::SystemSession(_) | AppEvent::WindowMinimized(_) => {
                        self.events.push(event);
                        EventOutcome::new(DirtyFlags::PAINT)
                    }
                    _ => EventOutcome::new(DirtyFlags::NONE),
                }
            }
            fn view(&mut self, _: &(), _: &mut ViewBuilder<'_>) {}
        }

        let primary_cfg = WindowConfig::default().with_title("Primary");
        let secondary_cfg = WindowConfig::default().with_title("Secondary");
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |_id: WindowId, _: &WindowConfig| {
                SessionWindowApp { events: Vec::new() }
            });
        coord.register_headless_window(WindowId(1), primary_cfg);
        coord.register_headless_window(WindowId(2), secondary_cfg);

        for wid in [WindowId(1), WindowId(2)] {
            let ctx = coord.registry_mut().get_mut(wid).unwrap();
            let mut pacer = FramePacer::at_60_hz();
            assert!(ctx.apply_system_session_event(&mut pacer, SystemSessionEvent::SessionLocked));
            assert!(
                ctx.apply_system_session_event(&mut pacer, SystemSessionEvent::SessionSwitched)
            );
            assert!(
                ctx.apply_system_session_event(&mut pacer, SystemSessionEvent::PowerSuspending)
            );
            assert!(ctx.apply_system_session_event(&mut pacer, SystemSessionEvent::PowerResumed));
            assert!(!ctx.apply_minimized_event(&mut pacer, true));
            assert!(ctx.apply_minimized_event(&mut pacer, false));
        }

        for wid in [WindowId(1), WindowId(2)] {
            let ctx = coord.registry().get(wid).unwrap();
            assert_eq!(
                ctx.runtime.app().events,
                vec![
                    AppEvent::SystemSession(SystemSessionEvent::SessionLocked),
                    AppEvent::SystemSession(SystemSessionEvent::SessionSwitched),
                    AppEvent::SystemSession(SystemSessionEvent::PowerSuspending),
                    AppEvent::SystemSession(SystemSessionEvent::PowerResumed),
                    AppEvent::WindowMinimized(true),
                    AppEvent::WindowMinimized(false),
                ]
            );
        }
    }

    #[test]
    fn targeted_standard_window_controls_queue_live_syncs_and_activations() {
        let cfg_a = WindowConfig::default().with_title("Main");
        let mut cfg_b = WindowConfig::default().with_title("Detached");
        cfg_b.floating_policy.no_activate = true;
        let mut coord =
            MultiWindowCoordinator::new(cfg_a.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
        let win_a = WindowId(1);
        let win_b = WindowId(2);
        coord.register_headless_window(win_a, cfg_a);
        coord.register_headless_window(win_b, cfg_b);

        assert!(coord.set_target_window_outer_position(win_b, 320, 180));
        assert_eq!(
            coord.outer_bounds(win_b).map(|r| (r.x, r.y)),
            Some((320, 180))
        );
        assert!(coord.set_target_window_visible(win_b, false));
        assert_eq!(coord.window_visible(win_b), Some(false));
        let syncs = coord.take_pending_floating_syncs();
        let b_sync = syncs
            .into_iter()
            .find(|(id, _)| *id == win_b)
            .map(|(_, s)| s)
            .expect("target window live sync queued");
        assert_eq!(b_sync.visible, Some(false));
        assert_eq!(b_sync.outer_rect.map(|r| (r.x, r.y)), Some((320, 180)));

        assert!(coord.activate_target_window(win_b));
        assert_eq!(coord.window_visible(win_b), Some(true));
        assert_eq!(coord.focused_window_id(), Some(win_b));
        assert_eq!(coord.take_pending_window_activations(), vec![win_b]);
        assert!(coord.take_pending_window_activations().is_empty());

        // 校验保捕获视觉隐身与定向鼠标穿透：绝不修改 visible，同步排入 FloatingLiveSync 并记录离屏状态表。
        assert_eq!(coord.window_visual_stealth(win_a), Some(false));
        assert_eq!(coord.window_click_through(win_b), Some(false));
        assert!(coord.set_target_window_visual_stealth(win_a, true));
        assert!(coord.set_target_window_click_through(win_b, true));
        assert_eq!(coord.window_visual_stealth(win_a), Some(true));
        assert_eq!(coord.window_visible(win_a), Some(true));
        assert_eq!(coord.window_click_through(win_b), Some(true));

        let stealth_syncs = coord.take_pending_floating_syncs();
        let a_sync = stealth_syncs
            .iter()
            .find(|(id, _)| *id == win_a)
            .map(|(_, s)| *s)
            .expect("win_a stealth sync queued");
        assert_eq!(a_sync.visual_stealth, Some(true));
        assert_eq!(a_sync.visible, None);
        let b_ct_sync = stealth_syncs
            .iter()
            .find(|(id, _)| *id == win_b)
            .map(|(_, s)| *s)
            .expect("win_b click_through sync queued");
        assert_eq!(b_ct_sync.click_through, Some(true));

        assert!(coord.set_target_window_visual_stealth(win_a, false));
        assert!(coord.set_target_window_click_through(win_b, false));
        assert_eq!(coord.window_visual_stealth(win_a), Some(false));
        assert_eq!(coord.window_click_through(win_b), Some(false));
    }

    #[test]
    fn swapchain_recreate_retries_when_driver_extent_lags_or_is_empty() {
        assert!(should_retry_swapchain_after_recreate(
            (1920, 1080),
            (194, 32)
        ));
        assert!(should_retry_swapchain_after_recreate((1920, 1080), (0, 0)));
        assert!(!should_retry_swapchain_after_recreate(
            (1920, 1080),
            (1920, 1080)
        ));
    }

    #[test]
    fn resize_anchor_maps_all_four_quadrants_to_present_gravity() {
        use unbound_gpu::{PresentGravity, PresentGravityAxis};
        use unbound_platform::ResizeAnchor;

        assert_eq!(
            resize_anchor_to_present_gravity(ResizeAnchor::NONE),
            PresentGravity::new(PresentGravityAxis::Min, PresentGravityAxis::Min)
        );
        assert_eq!(
            resize_anchor_to_present_gravity(ResizeAnchor::new(true, false)),
            PresentGravity::new(PresentGravityAxis::Max, PresentGravityAxis::Min)
        );
        assert_eq!(
            resize_anchor_to_present_gravity(ResizeAnchor::new(false, true)),
            PresentGravity::new(PresentGravityAxis::Min, PresentGravityAxis::Max)
        );
        assert_eq!(
            resize_anchor_to_present_gravity(ResizeAnchor::new(true, true)),
            PresentGravity::new(PresentGravityAxis::Max, PresentGravityAxis::Max)
        );
    }

    #[test]
    fn clearing_resize_anchor_does_not_trigger_swapchain_recreate() {
        use unbound_gpu::{PresentGravity, PresentSyncMode};
        use unbound_platform::ResizeAnchor;

        let exts = vec!["VK_EXT_swapchain_maintenance1".to_string()];
        let dragging = build_present_config(
            &exts,
            PresentSyncMode::Auto,
            CompositeAlphaMode::Opaque,
            ResizeAnchor::new(true, true),
        );
        let cleared = build_present_config(
            &exts,
            PresentSyncMode::Auto,
            CompositeAlphaMode::Opaque,
            ResizeAnchor::NONE,
        );

        assert_eq!(dragging.present_gravity, PresentGravity::BOTTOM_RIGHT);
        assert_eq!(cleared.present_gravity, PresentGravity::TOP_LEFT);
        assert!(!dragging.needs_swapchain_recreate(&cleared));
        assert!(!cleared.needs_swapchain_recreate(&dragging));
    }

    #[test]
    fn deferred_show_arms_for_non_one_primary_window_id_and_guards_windowless_exit() {
        let primary_cfg = WindowConfig {
            visible: false,
            ..WindowConfig::default()
        };
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        coord.primary_splash = crate::splash::SplashConfig::enabled();
        coord.primary_deferred_show = true;

        // 模拟 Win32 原生 HWND 句柄对应的非 WindowId(1) 主窗口 ID。
        let win32_primary_id = WindowId(0x001A_0524);
        let primary_app = TaggedApp {
            window_id: win32_primary_id,
            events: Vec::new(),
        };
        let mut primary_ctx = WindowContext::new_boxed(primary_app, &primary_cfg);
        assert!(
            coord.configure_primary_splash_for_ctx(&mut primary_ctx, primary_cfg.role),
            "non-WindowId(1) primary window must arm splash and deferred show"
        );
        assert!(primary_ctx.splash.is_some());
        assert!(primary_ctx.deferred_show_on_first_frame);
        let _ = coord.registry.insert(win32_primary_id, primary_ctx);
        coord.registry.set_visible(win32_primary_id, false);

        // 首帧提交前即使尚未挂载托盘，也不得误判为无窗退出。
        assert_eq!(coord.visible_window_count(), 0);
        assert!(coord.has_pending_deferred_show());
        assert!(!coord.should_exit_windowless_now());

        // 后续副窗不应再次挂载主窗口启动画面或延迟显窗。
        let secondary_id = WindowId(0x001A_0888);
        let secondary_cfg = WindowConfig::default();
        let secondary_app = TaggedApp {
            window_id: secondary_id,
            events: Vec::new(),
        };
        let mut secondary_ctx = WindowContext::new(secondary_app, &secondary_cfg);
        assert!(
            !coord.configure_primary_splash_for_ctx(&mut secondary_ctx, secondary_cfg.role),
            "secondary window must not arm primary splash"
        );
        assert!(secondary_ctx.splash.is_none());
        assert!(!secondary_ctx.deferred_show_on_first_frame);

        // 模拟首帧提交后延迟显窗完成：恢复可见且不再阻塞后续真实无窗退出判定。
        if let Some(ctx) = coord.registry.get_mut(win32_primary_id) {
            ctx.first_frame_presented = true;
            ctx.deferred_show_on_first_frame = false;
            ctx.residency.set_visible(true);
        }
        coord.registry.set_visible(win32_primary_id, true);
        assert!(!coord.has_pending_deferred_show());
        assert_eq!(coord.visible_window_count(), 1);
        assert!(!coord.should_exit_windowless_now());

        coord.registry.set_visible(win32_primary_id, false);
        assert!(coord.should_exit_windowless_now());
    }

    #[test]
    fn ghost_floating_window_defers_native_show_until_first_present() {
        let mut ghost_cfg = WindowConfig::default().with_role(WindowRole::Ghost);
        ghost_cfg.visible = true;
        let ghost_req = PendingWindowRequest::floating(ghost_cfg, WindowId(1), 42);
        assert!(ghost_req.defer_show_on_first_frame);
        assert!(
            !ghost_req.config.visible,
            "Ghost 浮窗创建期必须先保持隐藏态，待首帧 present 后再显现"
        );

        let mut hidden_ghost = WindowConfig::default().with_role(WindowRole::Ghost);
        hidden_ghost.visible = false;
        let hidden_req = PendingWindowRequest::floating(hidden_ghost, WindowId(1), 43);
        assert!(!hidden_req.defer_show_on_first_frame);
        assert!(!hidden_req.config.visible);

        let std_cfg = WindowConfig {
            visible: true,
            ..WindowConfig::default()
        };
        let std_req = PendingWindowRequest::floating(std_cfg, WindowId(1), 44);
        assert!(!std_req.defer_show_on_first_frame);
        assert!(std_req.config.visible);
    }

    #[test]
    fn deferred_reveal_state_machine_covers_coalesce_cancel_and_fallback() {
        let mut reveal = crate::DeferredRevealState::new();
        assert!(!reveal.is_pending());
        assert!(!reveal.wants_activate_foreground());

        // 已可见窗口请求显示走即时路径，不进入挂起态。
        assert!(!reveal.request_show(true, false));
        assert!(!reveal.is_pending());
        assert!(!reveal.note_activate_foreground());

        // 隐藏态窗口请求复显 -> 合并 ActivateForeground -> present 成功后消费显窗与激活。
        assert!(reveal.request_show(false, false));
        assert!(reveal.is_pending());
        assert!(!reveal.wants_activate_foreground());
        assert!(reveal.note_activate_foreground());
        assert!(reveal.wants_activate_foreground());
        // 挂起期间重复收到 SetVisible(true) 不得冲掉已合并的 activate_foreground。
        assert!(reveal.request_show(true, false));
        assert!(reveal.wants_activate_foreground());
        assert_eq!(
            reveal.on_frame_presented(),
            Some(crate::DeferredRevealAction {
                activate_foreground: true,
            })
        );
        assert!(!reveal.is_pending());
        assert_eq!(reveal.on_frame_presented(), None);

        // 隐藏态请求复显后，若中途收到 SetVisible(false) 必须取消挂起，后续 present 不得再显窗。
        assert!(reveal.request_show(false, true));
        assert!(reveal.is_pending());
        assert!(reveal.cancel());
        assert!(!reveal.is_pending());
        assert!(!reveal.wants_activate_foreground());
        assert_eq!(reveal.on_frame_presented(), None);

        // 零尺寸 / 最小化 / 帧跳过兜底路径必须立即消费挂起态并触发显窗。
        assert!(reveal.request_show(false, false));
        assert!(reveal.note_activate_foreground());
        assert_eq!(
            reveal.fallback_reveal(),
            Some(crate::DeferredRevealAction {
                activate_foreground: true,
            })
        );
        assert!(!reveal.is_pending());
        assert_eq!(reveal.fallback_reveal(), None);
    }

    #[test]
    fn coordinator_pending_deferred_reveal_blocks_windowless_exit_and_wakes_immediately() {
        let cfg = WindowConfig::default();
        let mut coord =
            MultiWindowCoordinator::new(cfg.clone(), |id: WindowId, _: &WindowConfig| TaggedApp {
                window_id: id,
                events: Vec::new(),
            });
        coord.register_headless_window(WindowId(1), cfg);

        // 隐藏窗口且无存活托盘时，正常情况下会触发无窗退出。
        if let Some(ctx) = coord.registry.get_mut(WindowId(1)) {
            ctx.residency.set_visible(false);
            ctx.set_pacer_visible(false);
        }
        coord.registry.set_visible(WindowId(1), false);
        assert!(!coord.has_pending_deferred_show());
        assert!(coord.should_exit_windowless_now());

        // 挂起隐藏态复显后，不得误判为无窗退出，且 next_wake 应立即唤醒事件循环驱动新帧。
        if let Some(ctx) = coord.registry.get_mut(WindowId(1)) {
            assert!(ctx.deferred_reveal.request_show(false, false));
            assert!(ctx.deferred_reveal.note_activate_foreground());
        }
        assert!(coord.has_pending_deferred_show());
        assert!(!coord.should_exit_windowless_now());
        assert!(coord.next_wake().is_some());

        // 收到 SetVisible(false) 取消后，恢复无窗退出判定。
        if let Some(ctx) = coord.registry.get_mut(WindowId(1)) {
            assert!(ctx.deferred_reveal.cancel());
        }
        assert!(!coord.has_pending_deferred_show());
        assert!(coord.should_exit_windowless_now());

        // 再次进入挂起态并模拟零尺寸/跳过帧兜底显窗完成。
        if let Some(ctx) = coord.registry.get_mut(WindowId(1)) {
            assert!(ctx.deferred_reveal.request_show(false, true));
            let action = ctx.deferred_reveal.fallback_reveal();
            assert_eq!(
                action,
                Some(crate::DeferredRevealAction {
                    activate_foreground: true,
                })
            );
            ctx.residency.set_visible(true);
            ctx.set_pacer_visible(true);
        }
        coord.registry.set_visible(WindowId(1), true);
        assert!(!coord.has_pending_deferred_show());
        assert!(!coord.should_exit_windowless_now());
    }

    #[test]
    fn deferred_hide_state_machine_covers_present_cancel_fallback_and_timeout() {
        use std::time::Duration;

        let mut hide = crate::DeferredHideState::new();
        let t0 = Instant::now();
        assert!(!hide.is_pending());
        assert_eq!(hide.deadline(), None);

        // 已隐藏窗口请求净帧隐藏走空操作，不进入挂起态。
        assert!(!hide.request_hide(false, t0));
        assert!(!hide.is_pending());

        // 可见窗口请求净帧隐藏进入挂起态，并记录极短兜底截止时间；重复请求不得推迟截止时间。
        assert!(hide.request_hide(true, t0));
        assert!(hide.is_pending());
        let expected_deadline = t0 + Duration::from_millis(crate::DEFAULT_DEFERRED_HIDE_TIMEOUT_MS);
        assert_eq!(hide.deadline(), Some(expected_deadline));
        assert!(hide.request_hide(true, t0 + Duration::from_millis(20)));
        assert_eq!(hide.deadline(), Some(expected_deadline));

        // 干净帧 present 消费挂起隐藏动作（仅消费一次）。
        assert!(hide.on_frame_presented());
        assert!(!hide.is_pending());
        assert!(!hide.on_frame_presented());

        // 等待期间收到显窗/激活请求取消挂起，后续 present 不得再误隐藏。
        assert!(hide.request_hide(true, t0));
        assert!(hide.cancel());
        assert!(!hide.is_pending());
        assert!(!hide.cancel());
        assert!(!hide.on_frame_presented());

        // 最小化 / 0x0 / 帧跳过 / 呈现失败兜底路径立即消费挂起隐藏。
        assert!(hide.request_hide(true, t0));
        assert!(hide.fallback_hide());
        assert!(!hide.is_pending());
        assert!(!hide.fallback_hide());

        // 超过极短超时上限时，poll_timeout 确定性消费挂起隐藏，防止卡死。
        assert!(hide.request_hide_with_timeout(true, t0, Duration::from_millis(60)));
        assert!(!hide.is_timed_out(t0 + Duration::from_millis(59)));
        assert!(!hide.poll_timeout(t0 + Duration::from_millis(59)));
        assert!(hide.is_pending());
        assert!(hide.is_timed_out(t0 + Duration::from_millis(60)));
        assert!(hide.poll_timeout(t0 + Duration::from_millis(60)));
        assert!(!hide.is_pending());
    }

    #[test]
    fn suspended_hidden_window_drains_async_custom_event_and_arms_reveal() {
        struct AsyncWakeApp;
        impl Application for AsyncWakeApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Custom {
                    id: 0x5749_4E45, ..
                } = event
                {
                    ctx.set_window_visible(true);
                    ctx.activate_window_foreground();
                    return EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, _view: &mut ViewBuilder<'_>) {}
        }

        let cfg = WindowConfig::default();
        let mut coord =
            MultiWindowCoordinator::new(cfg.clone(), |_: WindowId, _: &WindowConfig| AsyncWakeApp);
        coord.register_headless_window(WindowId(1), cfg);

        let sender = {
            let ctx = coord.registry.get_mut(WindowId(1)).unwrap();
            ctx.residency.set_visible(false);
            ctx.set_pacer_visible(false);
            assert!(ctx.should_skip_frame_for_throttle());
            ctx.runtime
                .context()
                .event_sender()
                .expect("async event sender")
        };

        assert!(sender.send(AppEvent::Custom {
            id: 0x5749_4E45,
            payload: String::new(),
        }));

        // 模拟隐藏挂起态收到跨线程唤醒：先 poll_async 再路由窗口命令，必须解除挂起并武装复显。
        {
            let ctx = coord.registry.get_mut(WindowId(1)).unwrap();
            let dirty = ctx.runtime.poll_async();
            assert_ne!(dirty, DirtyFlags::NONE);
        }
        let _ = coord.route_window_commands(WindowId(1));

        let ctx = coord.registry.get_mut(WindowId(1)).unwrap();
        assert!(ctx.deferred_reveal.is_pending() || ctx.residency.is_visible());
        assert!(!ctx.should_skip_frame_for_throttle());
    }

    #[test]
    fn coordinator_deferred_hide_waits_for_clean_present_cancels_on_show_and_blocks_premature_exit()
    {
        let cfg = WindowConfig::default();
        let mut coord =
            MultiWindowCoordinator::new(cfg.clone(), |id: WindowId, _: &WindowConfig| TaggedApp {
                window_id: id,
                events: Vec::new(),
            });
        coord.register_headless_window(WindowId(1), cfg);

        // 1. 发射 HideAfterCleanPresent：窗口保持可见等待净帧、立即安排唤醒且不触发无窗退出。
        if let Some(ctx) = coord.registry.get_mut(WindowId(1)) {
            ctx.runtime.context_mut().hide_window_after_present();
        }
        let _ = coord.route_window_commands(WindowId(1));
        assert!(coord.has_pending_deferred_hide());
        assert_eq!(coord.visible_window_count(), 1);
        assert!(
            coord
                .registry
                .get(WindowId(1))
                .unwrap()
                .residency
                .is_visible()
        );
        assert!(!coord.should_exit_windowless_now());
        assert!(coord.next_wake().is_some());

        // 2. 挂起期间收到 SetVisible(true) 或 ActivateForeground / activate_target_window 均立即取消挂起隐藏。
        if let Some(ctx) = coord.registry.get_mut(WindowId(1)) {
            ctx.runtime.context_mut().activate_window_foreground();
        }
        let _ = coord.route_window_commands(WindowId(1));
        assert!(!coord.has_pending_deferred_hide());

        if let Some(ctx) = coord.registry.get_mut(WindowId(1)) {
            ctx.runtime.context_mut().hide_window_after_present();
        }
        let _ = coord.route_window_commands(WindowId(1));
        assert!(coord.has_pending_deferred_hide());
        assert!(coord.activate_target_window(WindowId(1)));
        assert!(!coord.has_pending_deferred_hide());

        if let Some(ctx) = coord.registry.get_mut(WindowId(1)) {
            ctx.runtime.context_mut().hide_window_after_present();
        }
        let _ = coord.route_window_commands(WindowId(1));
        assert!(coord.has_pending_deferred_hide());
        if let Some(ctx) = coord.registry.get_mut(WindowId(1)) {
            ctx.runtime.context_mut().set_window_visible(true);
        }
        let _ = coord.route_window_commands(WindowId(1));
        assert!(!coord.has_pending_deferred_hide());

        // 3. 再次挂起净帧隐藏：即使注册表在挂起期间短暂无可见窗，也不得误触发无窗退出；
        //    直到干净帧 present 或兜底消费隐藏后才真正落入隐藏态。
        if let Some(ctx) = coord.registry.get_mut(WindowId(1)) {
            ctx.runtime.context_mut().hide_window_after_present();
        }
        let _ = coord.route_window_commands(WindowId(1));
        assert!(coord.has_pending_deferred_hide());
        coord.registry.set_visible(WindowId(1), false);
        assert!(!coord.should_exit_windowless_now());

        if let Some(ctx) = coord.registry.get_mut(WindowId(1)) {
            assert!(ctx.deferred_hide.on_frame_presented());
            ctx.residency.set_visible(false);
            ctx.set_pacer_visible(false);
            ctx.was_suspended = true;
        }
        assert!(!coord.has_pending_deferred_hide());
        assert!(coord.should_exit_windowless_now());
    }

    #[test]
    fn resized_event_syncs_maximized_before_callback_and_preserves_normal_bounds() {
        struct ResizeObserverApp {
            observed_resizes: Vec<(Vec2, bool)>,
        }

        impl Application for ResizeObserverApp {
            type State = ();

            fn init(&mut self, _: &mut AppContext) {}

            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: crate::AppEvent,
                ctx: &mut crate::AppContext,
            ) -> EventOutcome {
                if let crate::AppEvent::Resize { size } = event {
                    self.observed_resizes.push((size, ctx.window_maximized));
                    return EventOutcome::new(DirtyFlags::LAYOUT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let mut cfg = WindowConfig::default().with_title("Main");
        cfg.width = 900;
        cfg.height = 640;
        let mut coord =
            MultiWindowCoordinator::new(cfg.clone(), |_: WindowId, _: &WindowConfig| {
                ResizeObserverApp {
                    observed_resizes: Vec::new(),
                }
            });
        let main_id = WindowId(1);
        coord.register_headless_window(main_id, cfg);

        // 1. 非最大化尺寸变化：同步视口前 window_maximized 为 false，且 normal_bounds 刷新为当前外框。
        let normal_rect = ScreenRect::new(120, 80, 1024, 720);
        let applied = coord
            .registry_mut()
            .get_mut(main_id)
            .unwrap()
            .apply_resized_geometry(1024, 720, 1.0, false, normal_rect, None);
        assert!(applied);
        {
            let ctx = coord.registry().get(main_id).unwrap();
            assert!(!ctx.runtime.context().window_maximized);
            assert_eq!(ctx.outer_bounds(), normal_rect);
            assert_eq!(ctx.normal_bounds(), Some(normal_rect));
            assert!(ctx.swapchain_dirty);
            assert_eq!(
                ctx.runtime.app().observed_resizes.last().copied(),
                Some((Vec2::new(1024.0, 720.0), false))
            );
        }

        // 2. 最大化且平台未返回 native_normal：Resize 回调须即时观测到 window_maximized=true，
        //    同时 normal_bounds 保持最大化前常规外框，绝不被整屏外框覆写。
        let maximized_rect = ScreenRect::new(0, 0, 1920, 1040);
        let applied = coord
            .registry_mut()
            .get_mut(main_id)
            .unwrap()
            .apply_resized_geometry(1920, 1040, 1.0, true, maximized_rect, None);
        assert!(applied);
        {
            let ctx = coord.registry().get(main_id).unwrap();
            assert!(ctx.runtime.context().window_maximized);
            assert_eq!(ctx.outer_bounds(), maximized_rect);
            assert_eq!(ctx.normal_bounds(), Some(normal_rect));
            assert_eq!(
                ctx.runtime.app().observed_resizes.last().copied(),
                Some((Vec2::new(1920.0, 1040.0), true))
            );
        }

        // 3. 最大化且平台返回显式 native_normal：直接采信平台返回的常规外框。
        let native_preserved = ScreenRect::new(200, 110, 1100, 760);
        let wide_maximized = ScreenRect::new(0, 0, 2560, 1400);
        let applied = coord
            .registry_mut()
            .get_mut(main_id)
            .unwrap()
            .apply_resized_geometry(
                2560,
                1400,
                1.0,
                true,
                wide_maximized,
                Some(native_preserved),
            );
        assert!(applied);
        {
            let ctx = coord.registry().get(main_id).unwrap();
            assert!(ctx.runtime.context().window_maximized);
            assert_eq!(ctx.outer_bounds(), wide_maximized);
            assert_eq!(ctx.normal_bounds(), Some(native_preserved));
            assert_eq!(
                ctx.runtime.app().observed_resizes.last().copied(),
                Some((Vec2::new(2560.0, 1400.0), true))
            );
        }

        // 4. 取消最大化还原：Resize 回调即时观测到 window_maximized=false，且 normal_bounds 恢复跟随外框更新。
        let restored_rect = ScreenRect::new(240, 140, 1080, 700);
        let applied = coord
            .registry_mut()
            .get_mut(main_id)
            .unwrap()
            .apply_resized_geometry(1080, 700, 1.0, false, restored_rect, None);
        assert!(applied);
        {
            let ctx = coord.registry().get(main_id).unwrap();
            assert!(!ctx.runtime.context().window_maximized);
            assert_eq!(ctx.outer_bounds(), restored_rect);
            assert_eq!(ctx.normal_bounds(), Some(restored_rect));
            assert_eq!(
                ctx.runtime.app().observed_resizes.last().copied(),
                Some((Vec2::new(1080.0, 700.0), false))
            );
        }

        // 5. 零宽/零高边界：直接忽略，不污染最大化状态、外框、常规外框与 swapchain_dirty。
        coord
            .registry_mut()
            .get_mut(main_id)
            .unwrap()
            .swapchain_dirty = false;
        let zero_w = coord
            .registry_mut()
            .get_mut(main_id)
            .unwrap()
            .apply_resized_geometry(0, 700, 1.0, true, maximized_rect, None);
        let zero_h = coord
            .registry_mut()
            .get_mut(main_id)
            .unwrap()
            .apply_resized_geometry(1080, 0, 1.0, true, maximized_rect, None);
        assert!(!zero_w);
        assert!(!zero_h);
        let ctx = coord.registry().get(main_id).unwrap();
        assert!(!ctx.swapchain_dirty);
        assert!(!ctx.runtime.context().window_maximized);
        assert_eq!(ctx.outer_bounds(), restored_rect);
        assert_eq!(ctx.normal_bounds(), Some(restored_rect));
    }

    #[derive(Default)]
    struct BatchDropObserverApp;

    #[derive(Default)]
    struct BatchDropObserverState {
        hover_batches: Vec<(Vec<std::path::PathBuf>, Option<Vec2>, crate::Modifiers)>,
        drop_batches: Vec<(Vec<std::path::PathBuf>, Option<Vec2>, crate::Modifiers)>,
    }

    impl crate::Application for BatchDropObserverApp {
        type State = BatchDropObserverState;

        fn init(&mut self, _ctx: &mut crate::AppContext) -> Self::State {
            Self::State::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: crate::AppEvent,
            _ctx: &mut crate::AppContext,
        ) -> crate::EventOutcome {
            match event {
                crate::AppEvent::FileHover {
                    paths,
                    pos,
                    modifiers,
                } => {
                    state.hover_batches.push((paths, pos, modifiers));
                }
                crate::AppEvent::FileDrop {
                    paths,
                    pos,
                    modifiers,
                } => {
                    state.drop_batches.push((paths, pos, modifiers));
                }
                _ => {}
            }
            crate::EventOutcome::new(crate::DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, _view: &mut crate::ViewBuilder<'_>) {}
    }

    #[test]
    fn multi_file_inbound_drop_is_atomic_and_preserves_arbitrator_lifecycle() {
        let mut coord = MultiWindowCoordinator::new(
            WindowConfig::default(),
            |_: WindowId, _: &WindowConfig| BatchDropObserverApp,
        );
        let main_id = WindowId(1);
        coord.register_headless_window(main_id, WindowConfig::default());
        let files = vec![
            std::path::PathBuf::from("a.png"),
            std::path::PathBuf::from("b.png"),
            std::path::PathBuf::from("c.png"),
        ];
        let mods = unbound_platform::Modifiers {
            shift: true,
            control: true,
            alt: false,
            meta: false,
        };

        // Hover enters external DataDrag: arbitrator is active, but is_internal_drag_active stays false.
        coord.dispatch_platform_file_hover(
            main_id,
            PlatformFileDropEvent::new(files.clone(), Some((128.0, 256.0)), mods),
        );
        assert_eq!(
            coord.active_drag_kind(),
            unbound_workspace::ActiveDragKind::DataDrag {
                source_window: None,
                is_external: true,
            }
        );
        assert!(!coord.is_internal_drag_active());
        assert!(coord.allows_file_drop_zone());
        {
            let st = coord.registry().get(main_id).unwrap().runtime.state();
            assert_eq!(st.hover_batches.len(), 1);
            assert_eq!(st.hover_batches[0].0, files);
            assert_eq!(st.hover_batches[0].1, Some(Vec2::new(128.0, 256.0)));
            assert!(st.hover_batches[0].2.shift && st.hover_batches[0].2.ctrl);
        }

        // Atomic batch drop delivers all 3 files before ending the arbitrator session.
        coord.dispatch_platform_file_drop(
            main_id,
            PlatformFileDropEvent::new(files.clone(), Some((140.0, 280.0)), mods),
        );
        assert_eq!(
            coord.active_drag_kind(),
            unbound_workspace::ActiveDragKind::None
        );
        assert!(!coord.is_internal_drag_active());
        {
            let st = coord.registry().get(main_id).unwrap().runtime.state();
            assert_eq!(st.drop_batches.len(), 1);
            assert_eq!(st.drop_batches[0].0, files);
            assert_eq!(st.drop_batches[0].1, Some(Vec2::new(140.0, 280.0)));
        }
    }

    #[test]
    fn elevated_dual_gate_blocks_poll_when_internal_drag_is_active() {
        let mut coord = MultiWindowCoordinator::new(
            WindowConfig::default(),
            |_: WindowId, _: &WindowConfig| BatchDropObserverApp,
        );
        let main_id = WindowId(1);
        coord.register_headless_window(main_id, WindowConfig::default());

        assert!(!coord.is_internal_drag_active());
        let open_gate = unbound_platform::ElevatedHoverPollGate {
            mouse_down_inside: false,
            internal_drag_active: coord.is_internal_drag_active(),
        };
        assert!(open_gate.allows_poll());

        // 启动内部标签拖拽：is_internal_drag_active 必须为 true，双门禁彻底阻断管理员悬停轮询
        let started = coord
            .drag_arbitrator
            .try_begin(unbound_workspace::ActiveDragKind::TabDrag {
                source_window: unbound_workspace::WindowId(main_id.0),
                slot_id: unbound_workspace::SlotId(1),
                duplicate: false,
            });
        assert!(started.is_ok());
        assert!(coord.is_internal_drag_active());
        let blocked_gate = unbound_platform::ElevatedHoverPollGate {
            mouse_down_inside: false,
            internal_drag_active: coord.is_internal_drag_active(),
        };
        assert!(!blocked_gate.allows_poll());

        // Ending internal tab drag re-opens the gate.
        let _ = coord
            .drag_arbitrator
            .end(unbound_workspace::ActiveDragKind::TabDrag {
                source_window: unbound_workspace::WindowId(main_id.0),
                slot_id: unbound_workspace::SlotId(1),
                duplicate: false,
            });
        assert!(!coord.is_internal_drag_active());

        // External DataDrag must not set is_internal_drag_active so elevated polling stays open.
        let external_drag = unbound_workspace::ActiveDragKind::DataDrag {
            source_window: None,
            is_external: true,
        };
        assert!(coord.drag_arbitrator.try_begin(external_drag).is_ok());
        assert!(!coord.is_internal_drag_active());
        let external_gate = unbound_platform::ElevatedHoverPollGate {
            mouse_down_inside: false,
            internal_drag_active: coord.is_internal_drag_active(),
        };
        assert!(external_gate.allows_poll());
        let _ = coord.drag_arbitrator.end(external_drag);

        // Internal DataDrag (is_external: false) must set is_internal_drag_active to true.
        let internal_data_drag = unbound_workspace::ActiveDragKind::DataDrag {
            source_window: Some(unbound_workspace::WindowId(main_id.0)),
            is_external: false,
        };
        assert!(coord.drag_arbitrator.try_begin(internal_data_drag).is_ok());
        assert!(coord.is_internal_drag_active());
        let _ = coord.drag_arbitrator.end(internal_data_drag);
        assert!(!coord.is_internal_drag_active());
    }

    #[test]
    fn window_context_invalidate_gpu_state_for_device_lost_resets_atlases_and_forces_theme_reupload()
     {
        struct RecoveryMultiApp;
        impl Application for RecoveryMultiApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), ui: &mut ViewBuilder<'_>) {
                ui.text_primary(0x8201, "Multi Window Recovery", 16.0, 400);
                ui.shell_icon(
                    0x8202,
                    unbound_widgets::ShellIconDesc::new(unbound_icons::FluentIcon::Folder)
                        .size(20.0),
                );
            }
        }

        let mut ctx = WindowContext::new(RecoveryMultiApp, &WindowConfig::default());
        let first = ctx.runtime.frame(0.0);
        assert!(!first.atlas_uploads.is_empty());

        // 首帧同步主题后，稳态帧不再上传 LUT。
        assert!(ctx.sync_theme_state_at(0.0, 0.0, unbound_anim::MotionPolicy::normal()));
        assert!(!ctx.sync_theme_state_at(0.1, 0.1, unbound_anim::MotionPolicy::normal()));

        let _ext = ctx
            .runtime
            .asset_hub_mut()
            .upload_external_rgba8(2, 2, true, vec![0xFFu8; 16]);
        let _ = ctx.runtime.step_logic_frame(0.0);

        ctx.invalidate_gpu_state_for_device_lost();

        assert!(ctx.external_gpu_slots.is_empty());
        assert!(ctx.runtime.needs_full_rebuild());
        assert_eq!(ctx.runtime.dirty(), DirtyFlags::ALL);
        assert_eq!(ctx.runtime.icon_atlas_stats().r8_entries, 0);
        assert_eq!(ctx.runtime.icon_atlas_stats().rgba8_entries, 0);

        // 相同主题下必须再次触发 4 KiB LUT 上传。
        assert!(ctx.sync_theme_state_at(0.2, 0.2, unbound_anim::MotionPolicy::normal()));
        assert!(!ctx.theme_driver.is_active());

        // 下一帧重新产出字形与图标图集上传，且旧外部纹理操作已清空。
        let recovered = ctx.runtime.frame(0.0);
        assert!(!recovered.atlas_uploads.is_empty());
        assert!(recovered.external_texture_ops.is_empty());
    }

    #[cfg(feature = "control-plane")]
    #[test]
    fn multi_window_config_passes_through_control_plane_builders_and_registers_gateway() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "unbound-mw-ctl-unit-{}-{nanos}",
            std::process::id()
        ));
        let primary_cfg = WindowConfig::default().with_title("Primary");
        let ctl_cfg = ControlPlaneConfig::default()
            .with_app_name("mw-ctl-unit")
            .with_policy(crate::ControlPlanePolicy::Enabled)
            .with_transport(crate::ControlPlaneTransport::LoopbackHttp)
            .with_no_auth(true)
            .with_runtime_dir(dir.clone());
        let custom_cmd = ControlCommandSpec {
            name: "app.ping_unit".to_owned(),
            description: "Unit test custom command".to_owned(),
            params_schema: serde_json::json!({ "type": "object" }),
            risk: crate::CommandRisk::ReadOnly,
        };
        let gw_ext: GatewayExtensionCallback = Arc::new(|method, _params| {
            if method == "app.ping_unit" {
                Some(Ok(serde_json::json!({ "pong": true })))
            } else {
                None
            }
        });
        let ui_ext: ExtensionCallback<TaggedApp> =
            Box::new(|_rt, method, _params| Ok(serde_json::json!({ "ui": method })));

        let config = MultiWindowConfig::<TaggedApp>::with_host(
            crate::host_capabilities::HostProfile::DesktopApp,
            primary_cfg.clone(),
        )
        .with_control_plane_config(ctl_cfg)
        .with_control_extension(ui_ext)
        .with_custom_commands(vec![custom_cmd.clone()])
        .with_gateway_extension(gw_ext);

        assert_eq!(config.control_plane_config.app_name, "mw-ctl-unit");
        assert!(config.control_extension.is_some());
        assert_eq!(config.custom_commands.len(), 1);
        assert!(config.gateway_extension.is_some());

        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            })
            .with_control_plane_config(config.control_plane_config)
            .with_custom_commands(config.custom_commands);
        coord.control_extension = config.control_extension;
        if let Some(ext) = config.gateway_extension {
            coord = coord.with_gateway_extension(ext);
        }

        coord.register_headless_window(WindowId(1), primary_cfg);
        coord.register_control_window(WindowId(1), "Primary", true, true, 800, 600);

        let gw = coord
            .control_gateway()
            .expect("control gateway must start after register_control_window");
        let cmds = gw.custom_commands();
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].name, custom_cmd.name);

        drop(coord);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn outbound_drag_modal_dispatches_feedback_in_realtime_before_runner_returns() {
        let seen_during_modal = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let seen_clone = std::rc::Rc::clone(&seen_during_modal);
        struct FeedbackProbeApp {
            seen: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
        }
        impl Application for FeedbackProbeApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), event: AppEvent, _: &mut AppContext) -> EventOutcome {
                match event {
                    AppEvent::ExternalDragFeedback(fb) => {
                        self.seen.borrow_mut().push(format!(
                            "feedback:{:?}:{:?}",
                            fb.negotiated_effect, fb.target_hwnd
                        ));
                    }
                    AppEvent::ExternalFileDragFinished(outcome) => {
                        self.seen.borrow_mut().push(format!("finished:{outcome:?}"));
                    }
                    _ => {}
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), _: &mut ViewBuilder<'_>) {}
        }

        let cfg = WindowConfig::default().with_title("ModalProbe");
        let mut ctx = WindowContext::new(FeedbackProbeApp { seen: seen_clone }, &cfg);
        let req = OutboundDragRequest {
            payload: PlatformDragPayload::from_files(vec![std::path::PathBuf::from("a.txt")]),
            allow_copy: true,
            allow_move: true,
            allow_link: false,
            excluded_hwnds: Vec::new(),
        };
        let driver = OutboundDragModalDriver::default().with_ghost_hwnd(0x1234, (14, 18));
        assert!(driver.disable_drag_source_helper);
        assert_eq!(driver.timer_interval_ms, 16);

        let mut redraw_count = 0_u32;
        let snapshot_before_return = std::rc::Rc::new(std::cell::Cell::new(0_usize));
        let snap_ref = std::rc::Rc::clone(&snapshot_before_return);
        let seen_inside = std::rc::Rc::clone(&seen_during_modal);

        let mut pacer = FramePacer::at_60_hz();
        let outcome = run_outbound_drag_realtime(
            &mut ctx,
            &mut pacer,
            &req,
            driver,
            || redraw_count += 1,
            |_req, _drv, cb| {
                let mut cb = cb.expect("realtime feedback callback");
                cb(ExternalDragFeedback {
                    target_hwnd: Some(0xBEEF),
                    target_process_id: None,
                    target_process_name: None,
                    target_integrity: unbound_platform::ProcessIntegrityLevel::Medium,
                    cursor_is_no_drop: false,
                    negotiated_effect: unbound_platform::FileDragEffect::Copy,
                    reject_reason: None,
                });
                // Verify feedback was ALREADY dispatched before runner returns!
                snap_ref.set(seen_inside.borrow().len());
                Ok(OutboundFileDragOutcome::Completed(
                    unbound_platform::FileDragEffect::Copy,
                ))
            },
        );

        assert_eq!(
            outcome,
            OutboundFileDragOutcome::Completed(unbound_platform::FileDragEffect::Copy)
        );
        assert_eq!(snapshot_before_return.get(), 1);
        assert_eq!(
            seen_during_modal.borrow().as_slice(),
            &[
                "feedback:Copy:Some(48879)".to_owned(),
                "finished:Completed(Copy)".to_owned(),
            ]
        );
        assert!(redraw_count >= 2);
    }

    #[test]
    fn outbound_drag_realtime_preserves_app_drag_session_without_pointer_cancel() {
        let pointer_cancels = std::rc::Rc::new(std::cell::Cell::new(0_usize));
        let drag_session_alive = std::rc::Rc::new(std::cell::Cell::new(true));
        let feedback_while_alive = std::rc::Rc::new(std::cell::Cell::new(0_usize));

        struct DragSessionApp {
            pointer_cancels: std::rc::Rc<std::cell::Cell<usize>>,
            drag_session_alive: std::rc::Rc<std::cell::Cell<bool>>,
            feedback_while_alive: std::rc::Rc<std::cell::Cell<usize>>,
        }
        impl Application for DragSessionApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), event: AppEvent, _: &mut AppContext) -> EventOutcome {
                match event {
                    AppEvent::PointerCancel { .. } => {
                        self.pointer_cancels.set(self.pointer_cancels.get() + 1);
                        self.drag_session_alive.set(false);
                    }
                    AppEvent::ExternalDragFeedback(_) if self.drag_session_alive.get() => {
                        self.feedback_while_alive
                            .set(self.feedback_while_alive.get() + 1);
                    }
                    _ => {}
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), v: &mut ViewBuilder<'_>) {
                v.text_primary(1, "DragSource", 14.0, 400);
            }
        }

        let cfg = WindowConfig::default().with_title("OutboundNoCancel");
        let mut ctx = WindowContext::new(
            DragSessionApp {
                pointer_cancels: std::rc::Rc::clone(&pointer_cancels),
                drag_session_alive: std::rc::Rc::clone(&drag_session_alive),
                feedback_while_alive: std::rc::Rc::clone(&feedback_while_alive),
            },
            &cfg,
        );
        // 模拟应用层已按下并进入内部拖拽。
        let _ = ctx.runtime.frame(0.0);
        let _ = ctx
            .runtime
            .pointer_down(Vec2::new(60.0, 60.0), crate::PointerButton::Left);

        let req = OutboundDragRequest {
            payload: PlatformDragPayload::from_files(vec![std::path::PathBuf::from("photo.png")]),
            allow_copy: true,
            allow_move: true,
            allow_link: false,
            excluded_hwnds: Vec::new(),
        };
        let driver = OutboundDragModalDriver::default();
        assert!(driver.disable_drag_source_helper);

        let mut pacer = FramePacer::at_60_hz();
        let outcome = run_outbound_drag_realtime(
            &mut ctx,
            &mut pacer,
            &req,
            driver,
            || {},
            |_req, _drv, cb| {
                let mut cb = cb.expect("realtime feedback callback");
                cb(ExternalDragFeedback {
                    target_hwnd: Some(0xCAFE),
                    target_process_id: None,
                    target_process_name: Some("explorer.exe".to_owned()),
                    target_integrity: unbound_platform::ProcessIntegrityLevel::Medium,
                    cursor_is_no_drop: false,
                    negotiated_effect: unbound_platform::FileDragEffect::Copy,
                    reject_reason: None,
                });
                Ok(OutboundFileDragOutcome::Cancelled)
            },
        );

        assert_eq!(outcome, OutboundFileDragOutcome::Cancelled);
        assert_eq!(
            pointer_cancels.get(),
            0,
            "run_outbound_drag_realtime must NOT emit PointerCancel before DoDragDrop"
        );
        assert!(
            drag_session_alive.get(),
            "internal drag session must survive outbound drag handoff for return-to-window drop"
        );
        assert_eq!(feedback_while_alive.get(), 1);
        assert!(
            !ctx.runtime.is_outbound_drag_active(),
            "outbound_drag_active must reset after modal loop returns"
        );
    }

    #[test]
    fn sync_drag_proxy_composite_drives_transparent_proxy_text_shaping() {
        let primary_cfg = WindowConfig::default().with_title("Primary");
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |id: WindowId, _: &WindowConfig| {
                TaggedApp {
                    window_id: id,
                    events: Vec::new(),
                }
            });
        let primary_id = WindowId(1);
        coord.register_headless_window(primary_id, primary_cfg);

        let hud_spec = unbound_widgets::DragFeedbackHudSpec::InAppFileDrag {
            effect: unbound_workspace::DropEffect::Copy,
            item_count: 6,
            target_label: Some("Favorites".to_owned()),
            hold_progress: None,
            reject_reason: None,
            guard_state: unbound_workspace::DragGuardVisualState::Armed,
        };
        let content = crate::DragProxyContent::hud_only(hud_spec).with_total_count(6);
        let screen_rect = ScreenRect::new(120, 140, 320, 120);

        // 1. 应用层通过 AppRuntime::sync_drag_proxy_composite 下发命令并由协调器路由。
        coord
            .registry_mut()
            .get_mut(primary_id)
            .unwrap()
            .runtime
            .sync_drag_proxy_composite("Copy 6 items", screen_rect, true, content);
        assert!(coord.route_window_commands(primary_id).is_empty());

        // 2. 取出待建 DragProxy 幽灵窗并完成注册绑定，验证内容自动注入且渲染出真实字形图元。
        let ghost_cfg = coord
            .take_window_request()
            .expect("SyncDragProxyComposite must spawn DragProxy ghost window");
        assert_eq!(ghost_cfg.ghost_purpose, Some(GhostPurpose::DragProxy));
        let proxy_id = WindowId(2);
        coord.register_headless_window(proxy_id, ghost_cfg);

        let proxy_ctx = coord.registry_mut().get_mut(proxy_id).unwrap();
        assert!(
            proxy_ctx.runtime.drag_proxy_content().is_some(),
            "DragProxy window must receive composite content upon binding"
        );
        proxy_ctx
            .runtime
            .sync_physical_viewport(Vec2::new(320.0, 120.0), 1.0);
        let _report = proxy_ctx.runtime.frame(0.0);
        let glyph_count = proxy_ctx
            .runtime
            .host_primitives()
            .iter()
            .filter(|p| p.prim_type() == unbound_gpu::PrimType::Glyph)
            .count();
        assert!(
            glyph_count > 0,
            "DragProxy transparent window must shape HUD and count badge text via UiWidget TextCtx"
        );

        // 3. 关闭代理窗后彻底清理渲染载荷，防止残留双影。
        coord.close_drag_proxy_ghost_window();
        assert!(
            coord
                .registry()
                .get(proxy_id)
                .unwrap()
                .runtime
                .drag_proxy_content()
                .is_none()
        );
    }

    #[test]
    fn single_platform_pacer_has_zero_drift_and_single_window_config_scope() {
        struct DummyApp;
        impl Application for DummyApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), _: &mut ViewBuilder<'_>) {}
        }

        let now = Instant::now();
        let cfg = WindowConfig::default();
        let mut ctx1 = WindowContext::new(DummyApp, &cfg);
        let mut ctx2 = WindowContext::new(DummyApp, &cfg);
        let mut state1 = PlatformState::new(
            &cfg,
            unbound_platform::Extent::new(800, 600),
            unbound_platform::PresentWaitPolicy::from_extensions(&[]),
        );
        let mut state2 = PlatformState::new(
            &cfg,
            unbound_platform::Extent::new(800, 600),
            unbound_platform::PresentWaitPolicy::from_extensions(&[]),
        );
        ctx1.flush_pending_to_platform_pacer(&mut state1.pacer, now);
        ctx2.flush_pending_to_platform_pacer(&mut state2.pacer, now);

        // 窗口 1 显式覆写交互上限，绝不隐式广播到窗口 2。
        let capped = unbound_platform::FramePacingConfig {
            interactive_cap: unbound_platform::InteractiveFrameRateCap::FollowInputWithCap(120),
            ..unbound_platform::FramePacingConfig::default()
        };
        ctx1.runtime.context_mut().set_frame_pacing_config(capped);
        sync_window_context_frame_pacing(&mut ctx1, &mut state1, now);
        sync_window_context_frame_pacing(&mut ctx2, &mut state2, now);

        assert_eq!(state1.pacer.pacing_config(), capped);
        assert_eq!(ctx1.frame_pacing_config(), capped);
        assert_eq!(
            ctx1.runtime.context().frame_pacing_telemetry(),
            state1.pacer.telemetry(now)
        );
        assert_eq!(
            state2.pacer.pacing_config().interactive_cap,
            unbound_platform::InteractiveFrameRateCap::Unlimited
        );
        assert_eq!(
            ctx2.runtime.context().frame_pacing_telemetry(),
            state2.pacer.telemetry(now)
        );

        // 静止窗口仅由平台单一 state.pacer 控制休眠，无双实例漂移。
        state1.pacer.on_present(now);
        state1.pacer.set_animating(false);
        assert!(
            state1.pacer.next_wake(now).is_none(),
            "idle window platform pacer must yield None so the event loop sleeps with 0% CPU"
        );
        state1.pacer.set_animating(true);
        assert!(state1.pacer.next_wake(now).is_some());
    }

    #[test]
    fn runtime_take_accessibility_update_emits_full_tree_with_children_and_idles_cleanly() {
        struct ButtonApp;
        impl Application for ButtonApp {
            type State = ();

            fn init(&mut self, _: &mut AppContext) {}

            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _: &(), ui: &mut crate::ViewBuilder<'_>) {
                ui.column(10, |ui| {
                    ui.button(
                        11,
                        unbound_widgets::ButtonDesc::new(unbound_math::Rect::ZERO, "Launch"),
                    );
                });
            }
        }

        let mut runtime = crate::AppRuntime::new(ButtonApp, Vec2::new(800.0, 600.0));
        // 首帧前根节点尚未生成，必须返回 None，防止向 UIA/AT-SPI 推送非法空树。
        assert!(runtime.take_accessibility_update().is_none());

        let _report = runtime.frame(0.0);
        let initial = runtime
            .take_accessibility_update()
            .expect("first frame must publish initial AccessKit TreeUpdate");
        assert!(
            initial.tree.is_some(),
            "initial accessibility update must include TreeInfo"
        );
        assert!(
            initial.nodes.len() > 1,
            "UIA/AccessKit tree must expose child control nodes alongside the root window, got {}",
            initial.nodes.len()
        );
        assert!(
            runtime.take_accessibility_update().is_none(),
            "subsequent idle poll without semantic mutations must emit None"
        );
    }

    #[test]
    fn multi_window_host_drag_active_dispatches_modifiers_changed_and_cleans_up_proxy_snapshot() {
        #[derive(Default)]
        struct ModProbeApp {
            seen_modifiers: Vec<crate::Modifiers>,
        }
        impl Application for ModProbeApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), event: AppEvent, _: &mut AppContext) -> EventOutcome {
                if let AppEvent::ModifiersChanged { modifiers } = event {
                    self.seen_modifiers.push(modifiers);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), _: &mut crate::ViewBuilder<'_>) {}
        }

        let primary_cfg = WindowConfig {
            title: "Primary".to_owned(),
            width: 640,
            height: 480,
            ..WindowConfig::default()
        };
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |_: WindowId, _: &WindowConfig| {
                ModProbeApp::default()
            });
        let primary_id = WindowId(1);
        coord.register_headless_window(primary_id, primary_cfg);

        // 1. 代理窗尚未激活且无指针交互时，修饰键变化不标脏。
        assert!(!coord.is_drag_proxy_active());
        let alt = crate::Modifiers {
            alt: true,
            ..crate::Modifiers::default()
        };
        let idle_dirty = coord
            .registry_mut()
            .get_mut(primary_id)
            .unwrap()
            .runtime
            .notify_modifiers_changed_with_active_drag(alt, false);
        assert_eq!(idle_dirty, DirtyFlags::NONE);

        // 2. 启动 DragProxy 复合内容后，is_drag_proxy_active() 为 true，宿主声明活跃拖拽态即可在静止悬停期即时派发修饰键事件。
        let hud_spec = unbound_widgets::DragFeedbackHudSpec::InAppFileDrag {
            effect: unbound_workspace::DropEffect::Move,
            item_count: 2,
            target_label: Some("Projects".to_owned()),
            hold_progress: None,
            reject_reason: None,
            guard_state: unbound_workspace::DragGuardVisualState::Armed,
        };
        let content =
            crate::DragProxyContent::with_texture_slot(hud_spec, 64, Vec2::new(160.0, 96.0), 2);
        coord.sync_drag_proxy_composite_state(
            primary_id,
            "Move 2 items",
            ScreenRect::new(100, 120, 280, 140),
            true,
            content,
        );
        assert!(coord.is_drag_proxy_active());

        let ctrl = crate::Modifiers {
            ctrl: true,
            ..crate::Modifiers::default()
        };
        let host_active = coord.is_drag_proxy_active();
        let active_dirty = coord
            .registry_mut()
            .get_mut(primary_id)
            .unwrap()
            .runtime
            .notify_modifiers_changed_with_active_drag(ctrl, host_active);
        assert!(active_dirty.contains(DirtyFlags::PAINT));
        assert_eq!(
            coord
                .registry()
                .get(primary_id)
                .unwrap()
                .runtime
                .app()
                .seen_modifiers,
            vec![ctrl],
            "active DragProxy session must deliver AppEvent::ModifiersChanged to the source window"
        );

        // 3. 绑定 DragProxy 窗口后验证本地纹理槽位与实时 HUD 字形并存，关闭后状态全部归零。
        let ghost_cfg = coord
            .take_window_request()
            .expect("DragProxy window request expected");
        let proxy_id = WindowId(2);
        coord.register_headless_window(proxy_id, ghost_cfg);
        let proxy_ctx = coord.registry_mut().get_mut(proxy_id).unwrap();
        proxy_ctx
            .runtime
            .sync_physical_viewport(Vec2::new(280.0, 140.0), 1.0);
        let _ = proxy_ctx.runtime.frame(0.0);
        assert!(proxy_ctx.runtime.host_primitives().iter().any(|p| {
            p.prim_type() == unbound_gpu::PrimType::Image && p.border_token_or_tex == 64
        }));
        assert!(
            proxy_ctx
                .runtime
                .host_primitives()
                .iter()
                .any(|p| p.prim_type() == unbound_gpu::PrimType::Glyph)
        );

        coord.close_drag_proxy_ghost_window();
        assert!(!coord.is_drag_proxy_active());
        assert!(coord.active_drag_proxy_shared_snapshot.is_none());
        assert!(coord.active_drag_proxy_source_snapshot.is_none());
    }
    #[test]
    fn drag_proxy_shared_snapshot_registers_reuses_across_frames_and_releases_on_close() {
        struct NoopApp;
        impl Application for NoopApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), _: &mut crate::ViewBuilder<'_>) {}
        }

        let Ok(gpu) = Gpu::new(GpuConfig::default()) else {
            eprintln!(
                "[skip] no Vulkan device available for DragProxy SharedSnapshotTexture closed-loop test"
            );
            return;
        };
        let shared_gpu = Arc::new(gpu);
        let Ok(source_renderer) = Renderer::new_shared(Arc::clone(&shared_gpu), 320, 200) else {
            eprintln!("[skip] failed to initialize source Renderer");
            return;
        };
        let Ok(proxy_renderer) = Renderer::new_shared(Arc::clone(&shared_gpu), 320, 200) else {
            eprintln!("[skip] failed to initialize proxy Renderer");
            return;
        };

        let primary_cfg = WindowConfig {
            title: "Primary".to_owned(),
            width: 320,
            height: 200,
            ..WindowConfig::default()
        };
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |_: WindowId, _: &WindowConfig| {
                NoopApp
            })
            .with_window_acquire_strategy(WindowAcquireStrategy::OnDemand);
        coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
        coord.shared_gpu = Some(Arc::clone(&shared_gpu));

        let main_id = WindowId(1);
        coord.register_headless_window(main_id, primary_cfg);
        coord.registry_mut().get_mut(main_id).unwrap().renderer = Some(source_renderer);

        // 构造源窗原始图元快照，并在源窗 Renderer 上离屏光栅化为共享纹理。
        let composite_a = Arc::new(unbound_widgets::DragSnapshotComposite {
            primitives: vec![unbound_widgets::primitive::surface(
                unbound_math::Rect::new(0.0, 0.0, 128.0, 72.0),
                6.0,
                unbound_theme::Token::PRIMARY,
                1,
            )],
            transforms: vec![unbound_gpu::GpuTransform::IDENTITY],
            clips: Vec::new(),
            payloads: Vec::new(),
            content_size: Vec2::new(128.0, 72.0),
            envelope_size: Vec2::new(128.0, 72.0),
            feather: unbound_gpu::SnapshotFeather::NONE,
            sampled_count: 2,
            synthesized_backplate_count: 1,
        });
        let shared_a = Arc::new(
            crate::rasterize_drag_snapshot_composite(
                coord
                    .registry_mut()
                    .get_mut(main_id)
                    .unwrap()
                    .renderer
                    .as_mut()
                    .unwrap(),
                &composite_a,
                1.0,
            )
            .expect("offscreen rasterization for shared_a must succeed"),
        );
        let shared_b = Arc::new(
            crate::rasterize_drag_snapshot_composite(
                coord
                    .registry_mut()
                    .get_mut(main_id)
                    .unwrap()
                    .renderer
                    .as_mut()
                    .unwrap(),
                &composite_a,
                1.0,
            )
            .expect("offscreen rasterization for shared_b must succeed"),
        );

        let hud_move = unbound_widgets::DragFeedbackHudSpec::InAppFileDrag {
            effect: unbound_workspace::DropEffect::Move,
            item_count: 4,
            target_label: Some("FolderA".to_owned()),
            hold_progress: None,
            reject_reason: None,
            guard_state: unbound_workspace::DragGuardVisualState::Armed,
        };
        let hud_copy = unbound_widgets::DragFeedbackHudSpec::InAppFileDrag {
            effect: unbound_workspace::DropEffect::Copy,
            item_count: 4,
            target_label: Some("FolderA".to_owned()),
            hold_progress: None,
            reject_reason: None,
            guard_state: unbound_workspace::DragGuardVisualState::Armed,
        };

        // 1. 通过 DragProxyContent::with_shared_snapshot 构造并验证 Arc::ptr_eq 语义与逻辑尺寸。
        let content_a1 = crate::DragProxyContent::with_shared_snapshot(
            hud_move.clone(),
            Arc::clone(&shared_a),
            4,
        );
        let content_a1_same = crate::DragProxyContent::with_shared_snapshot(
            hud_move.clone(),
            Arc::clone(&shared_a),
            4,
        );
        let content_b_diff =
            crate::DragProxyContent::with_shared_snapshot(hud_move, Arc::clone(&shared_b), 4);
        assert_eq!(content_a1, content_a1_same);
        assert_ne!(content_a1, content_b_diff);
        assert_eq!(content_a1.preview_size, Vec2::new(128.0, 72.0));
        assert!(content_a1.preview_snapshot.is_none());

        // 2. 启动 DragProxy 并绑定独立代理窗 Renderer，验证本地外部纹理槽位注册。
        coord.sync_drag_proxy_composite_state(
            main_id,
            "Move 4 items",
            ScreenRect::new(100, 100, 280, 160),
            true,
            content_a1,
        );
        let proxy_cfg = coord
            .take_window_request()
            .expect("DragProxy window request expected");
        let proxy_id = WindowId(2);
        coord.register_headless_window(proxy_id, proxy_cfg);
        coord.registry_mut().get_mut(proxy_id).unwrap().renderer = Some(proxy_renderer);
        coord.push_drag_proxy_content_to_window(proxy_id);

        let slot_frame_1 = {
            let proxy_ctx = coord.registry().get(proxy_id).unwrap();
            let (bound_tex, slot) = proxy_ctx
                .drag_proxy_bound_snapshot
                .as_ref()
                .expect("proxy window must bind local external texture slot");
            assert!(Arc::ptr_eq(bound_tex, &shared_a));
            let runtime_content = proxy_ctx
                .runtime
                .drag_proxy_content()
                .expect("proxy runtime must hold resolved DragProxyContent");
            assert_eq!(runtime_content.preview_texture_slot, Some(*slot));
            assert!(runtime_content.preview_snapshot.is_none());
            *slot
        };

        // 3. 跨帧更新 HUD（按 Ctrl 切为 Copy），但继续复用同一 Arc<SharedSnapshotTexture>：槽位 ID 必须零变动。
        let content_a2 = crate::DragProxyContent::with_shared_snapshot(
            hud_copy.clone(),
            Arc::clone(&shared_a),
            4,
        );
        coord.sync_drag_proxy_composite_state(
            main_id,
            "Copy 4 items",
            ScreenRect::new(124, 118, 280, 160),
            true,
            content_a2,
        );
        let slot_frame_2 = {
            let proxy_ctx = coord.registry().get(proxy_id).unwrap();
            let (bound_tex, slot) = proxy_ctx
                .drag_proxy_bound_snapshot
                .as_ref()
                .expect("proxy slot must remain bound across frames");
            assert!(Arc::ptr_eq(bound_tex, &shared_a));
            *slot
        };
        assert_eq!(
            slot_frame_2, slot_frame_1,
            "reusing the same SharedSnapshotTexture across frames must keep the same local slot"
        );

        // 4. 切换为新的 SharedSnapshotTexture 后，绑定对象切换至 shared_b。
        let content_b = crate::DragProxyContent::with_shared_snapshot(
            hud_copy.clone(),
            Arc::clone(&shared_b),
            4,
        );
        coord.sync_drag_proxy_composite_state(
            main_id,
            "Copy 4 items",
            ScreenRect::new(132, 126, 280, 160),
            true,
            content_b,
        );
        {
            let proxy_ctx = coord.registry().get(proxy_id).unwrap();
            let (bound_tex, slot) = proxy_ctx
                .drag_proxy_bound_snapshot
                .as_ref()
                .expect("proxy slot must rebind to shared_b");
            assert!(Arc::ptr_eq(bound_tex, &shared_b));
            assert_eq!(
                proxy_ctx
                    .runtime
                    .drag_proxy_content()
                    .and_then(|c| c.preview_texture_slot),
                Some(*slot)
            );
        }

        // 5. 验证源窗原始 preview_snapshot 自动离屏光栅化 + 同指针跨帧缓存复用 + 代理窗剥离原始图元。
        let raw_snap_content =
            crate::DragProxyContent::with_snapshot(hud_copy.clone(), Arc::clone(&composite_a), 2);
        coord.sync_drag_proxy_composite_state(
            main_id,
            "Auto rasterize",
            ScreenRect::new(140, 130, 280, 160),
            true,
            raw_snap_content.clone(),
        );
        let cached_tex_1 = coord
            .active_drag_proxy_shared_snapshot
            .as_ref()
            .expect(
                "source Renderer must rasterize raw preview_snapshot into SharedSnapshotTexture",
            )
            .clone();
        coord.sync_drag_proxy_composite_state(
            main_id,
            "Auto rasterize frame 2",
            ScreenRect::new(148, 134, 280, 160),
            true,
            raw_snap_content,
        );
        let cached_tex_2 = coord
            .active_drag_proxy_shared_snapshot
            .as_ref()
            .expect("cached SharedSnapshotTexture must persist across frames")
            .clone();
        assert!(
            Arc::ptr_eq(&cached_tex_1, &cached_tex_2),
            "identical Arc<DragSnapshotComposite> at same DPI must reuse cached SharedSnapshotTexture"
        );
        assert!(
            coord
                .registry()
                .get(proxy_id)
                .unwrap()
                .runtime
                .drag_proxy_content()
                .is_some_and(|c| c.preview_texture_slot.is_some() && c.preview_snapshot.is_none()),
            "proxy window must strip raw preview_snapshot once local texture slot is bound"
        );

        // 6. 关闭 DragProxy 后释放本地槽位并清空全部协调器快照缓存（且重复关闭幂等）。
        coord.close_drag_proxy_ghost_window();
        assert!(!coord.is_drag_proxy_active());
        assert!(coord.active_drag_proxy_shared_snapshot.is_none());
        assert!(coord.active_drag_proxy_source_snapshot.is_none());
        {
            let proxy_ctx = coord.registry().get(proxy_id).unwrap();
            assert!(proxy_ctx.drag_proxy_bound_snapshot.is_none());
            assert!(proxy_ctx.runtime.drag_proxy_content().is_none());
        }
        coord.close_drag_proxy_ghost_window();

        // 显式清理测试用双 Renderer。
        for wid in [proxy_id, main_id] {
            if let Some(ctx) = coord.registry_mut().get_mut(wid) {
                ctx.destroy_vulkan();
            }
        }
    }

    #[test]
    fn drag_proxy_live_content_updates_set_floating_live_sync_request_redraw() {
        struct NoopApp;
        impl Application for NoopApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), _: &mut crate::ViewBuilder<'_>) {}
        }

        let primary_cfg = WindowConfig {
            title: "Primary".to_owned(),
            width: 320,
            height: 200,
            ..WindowConfig::default()
        };
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |_: WindowId, _: &WindowConfig| {
                NoopApp
            })
            .with_window_acquire_strategy(WindowAcquireStrategy::OnDemand);
        coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());

        let main_id = WindowId(1);
        coord.register_headless_window(main_id, primary_cfg);

        let hud_move = unbound_widgets::DragFeedbackHudSpec::InAppFileDrag {
            effect: unbound_workspace::DropEffect::Move,
            item_count: 2,
            target_label: Some("Inbox".to_owned()),
            hold_progress: None,
            reject_reason: None,
            guard_state: unbound_workspace::DragGuardVisualState::Armed,
        };
        let hud_copy = unbound_widgets::DragFeedbackHudSpec::InAppFileDrag {
            effect: unbound_workspace::DropEffect::Copy,
            item_count: 2,
            target_label: Some("Inbox".to_owned()),
            hold_progress: None,
            reject_reason: None,
            guard_state: unbound_workspace::DragGuardVisualState::Armed,
        };

        // 1. 首次创建并注册 DragProxy 代理窗。
        let content_1 =
            crate::DragProxyContent::with_texture_slot(hud_move, 11, Vec2::new(120.0, 80.0), 2);
        coord.sync_drag_proxy_composite_state(
            main_id,
            "Move 2 items",
            ScreenRect::new(100, 100, 260, 140),
            true,
            content_1,
        );
        let proxy_cfg = coord
            .take_window_request()
            .expect("initial DragProxy window request expected");
        let proxy_id = WindowId(2);
        coord.register_headless_window(proxy_id, proxy_cfg);

        // 模拟首帧同步已刷出至原生窗口，清空 pending_floating_live_syncs。
        coord.pending_floating_live_syncs.clear();

        // 2. 代理窗可见状态下连续第一次推送内容更新：必须置位 request_redraw == true。
        let content_2 = crate::DragProxyContent::with_texture_slot(
            hud_copy.clone(),
            11,
            Vec2::new(120.0, 80.0),
            2,
        );
        coord.sync_drag_proxy_composite_state(
            main_id,
            "Copy 2 items",
            ScreenRect::new(100, 100, 260, 140),
            true,
            content_2,
        );
        let sync_first = coord
            .pending_floating_live_syncs
            .get(&proxy_id)
            .copied()
            .expect("first live content sync must enqueue FloatingLiveSync for proxy_id");
        assert!(
            sync_first.request_redraw,
            "first live DragProxy content update must set request_redraw = true"
        );

        // 模拟事件循环消费完毕后再做第二次连续推送（同位置同可见态、内容更新）。
        coord.pending_floating_live_syncs.clear();
        let content_3 =
            crate::DragProxyContent::with_texture_slot(hud_copy, 12, Vec2::new(128.0, 84.0), 3);
        coord.sync_drag_proxy_composite_state(
            main_id,
            "Copy 3 items",
            ScreenRect::new(100, 100, 260, 140),
            true,
            content_3,
        );
        let sync_second = coord
            .pending_floating_live_syncs
            .get(&proxy_id)
            .copied()
            .expect("second live content sync must enqueue FloatingLiveSync for proxy_id");
        assert!(
            sync_second.request_redraw,
            "second consecutive DragProxy content update must also set request_redraw = true"
        );

        // 3. 直接调用 push_drag_proxy_content_to_window 路径同样不得遗漏 request_redraw。
        coord.pending_floating_live_syncs.clear();
        coord.push_drag_proxy_content_to_window(proxy_id);
        assert!(
            coord
                .pending_floating_live_syncs
                .get(&proxy_id)
                .is_some_and(|sync| sync.request_redraw),
            "push_drag_proxy_content_to_window must always set request_redraw = true"
        );
    }

    #[test]
    fn drag_proxy_consecutive_drags_clear_stale_snapshots_and_defer_arc_retirement() {
        struct NoopApp;
        impl Application for NoopApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), _: &mut crate::ViewBuilder<'_>) {}
        }

        let primary_cfg = WindowConfig {
            title: "Primary".to_owned(),
            width: 320,
            height: 200,
            ..WindowConfig::default()
        };
        let mut coord =
            MultiWindowCoordinator::new(primary_cfg.clone(), |_: WindowId, _: &WindowConfig| {
                NoopApp
            })
            .with_window_acquire_strategy(WindowAcquireStrategy::OnDemand);
        coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());

        let main_id = WindowId(1);
        coord.register_headless_window(main_id, primary_cfg);

        // 1. 纯无头路径：连续两次拖拽之间关闭代理窗后不得残留旧 active_drag_proxy_content / source_snapshot。
        let snap_1 = Arc::new(unbound_widgets::DragSnapshotComposite {
            primitives: vec![unbound_widgets::primitive::surface(
                unbound_math::Rect::new(0.0, 0.0, 96.0, 64.0),
                4.0,
                unbound_theme::Token::PRIMARY,
                1,
            )],
            transforms: vec![unbound_gpu::GpuTransform::IDENTITY],
            clips: Vec::new(),
            payloads: Vec::new(),
            content_size: Vec2::new(96.0, 64.0),
            envelope_size: Vec2::new(96.0, 64.0),
            feather: unbound_gpu::SnapshotFeather::NONE,
            sampled_count: 1,
            synthesized_backplate_count: 1,
        });
        let snap_2 = Arc::new(unbound_widgets::DragSnapshotComposite {
            primitives: vec![unbound_widgets::primitive::surface(
                unbound_math::Rect::new(0.0, 0.0, 160.0, 88.0),
                6.0,
                unbound_theme::Token::ACCENT,
                1,
            )],
            transforms: vec![unbound_gpu::GpuTransform::IDENTITY],
            clips: Vec::new(),
            payloads: Vec::new(),
            content_size: Vec2::new(160.0, 88.0),
            envelope_size: Vec2::new(160.0, 88.0),
            feather: unbound_gpu::SnapshotFeather::NONE,
            sampled_count: 1,
            synthesized_backplate_count: 1,
        });

        let content_round_1 = crate::DragProxyContent::with_snapshot(
            unbound_widgets::DragFeedbackHudSpec::tab_drag("Drag 1"),
            Arc::clone(&snap_1),
            1,
        );
        coord.sync_drag_proxy_composite_state(
            main_id,
            "Drag 1",
            ScreenRect::new(80, 80, 240, 130),
            true,
            content_round_1,
        );
        let proxy_cfg = coord
            .take_window_request()
            .expect("first drag must request DragProxy window");
        let proxy_id = WindowId(2);
        coord.register_headless_window(proxy_id, proxy_cfg);

        coord.close_drag_proxy_ghost_window();
        assert!(coord.active_drag_proxy_content.is_none());
        assert!(coord.active_drag_proxy_shared_snapshot.is_none());
        assert!(coord.active_drag_proxy_source_snapshot.is_none());
        assert!(
            coord
                .registry()
                .get(proxy_id)
                .unwrap()
                .runtime
                .drag_proxy_content()
                .is_none()
        );

        let content_round_2 = crate::DragProxyContent::with_snapshot(
            unbound_widgets::DragFeedbackHudSpec::tab_drag("Drag 2"),
            Arc::clone(&snap_2),
            3,
        );
        coord.sync_drag_proxy_composite_state(
            main_id,
            "Drag 2",
            ScreenRect::new(140, 120, 280, 150),
            true,
            content_round_2.clone(),
        );
        assert_eq!(
            coord.active_drag_proxy_content,
            Some(content_round_2.clone())
        );
        assert_eq!(
            coord
                .registry()
                .get(proxy_id)
                .unwrap()
                .runtime
                .drag_proxy_content(),
            Some(&content_round_2)
        );
        coord.close_drag_proxy_ghost_window();

        // 2. Vulkan 共享快照闭环路径：验证 with_shared_snapshot 默认圆角为 0.0、关闭后延迟退役不提前 Drop，
        //    以及二次拖拽替换新快照且最终销毁渲染器时彻底释放无泄漏。
        let Ok(gpu) = Gpu::new(GpuConfig::default()) else {
            return;
        };
        let shared_gpu = Arc::new(gpu);
        let Ok(source_renderer) = Renderer::new_shared(Arc::clone(&shared_gpu), 320, 200) else {
            return;
        };
        let Ok(proxy_renderer) = Renderer::new_shared(Arc::clone(&shared_gpu), 320, 200) else {
            return;
        };
        coord.shared_gpu = Some(Arc::clone(&shared_gpu));
        coord.registry_mut().get_mut(main_id).unwrap().renderer = Some(source_renderer);
        coord.registry_mut().get_mut(proxy_id).unwrap().renderer = Some(proxy_renderer);

        let shared_1 = Arc::new(
            crate::rasterize_drag_snapshot_composite(
                coord
                    .registry_mut()
                    .get_mut(main_id)
                    .unwrap()
                    .renderer
                    .as_mut()
                    .unwrap(),
                &snap_1,
                1.0,
            )
            .expect("offscreen rasterization for shared_1 must succeed"),
        );
        let shared_2 = Arc::new(
            crate::rasterize_drag_snapshot_composite(
                coord
                    .registry_mut()
                    .get_mut(main_id)
                    .unwrap()
                    .renderer
                    .as_mut()
                    .unwrap(),
                &snap_2,
                1.0,
            )
            .expect("offscreen rasterization for shared_2 must succeed"),
        );
        let weak_1 = Arc::downgrade(&shared_1);
        let weak_2 = Arc::downgrade(&shared_2);

        let gpu_content_1 = crate::DragProxyContent::with_shared_snapshot(
            unbound_widgets::DragFeedbackHudSpec::tab_drag("GPU Drag 1"),
            shared_1,
            1,
        );
        assert_eq!(
            gpu_content_1.corner_radius, 0.0,
            "with_shared_snapshot must default corner_radius to 0.0"
        );
        coord.sync_drag_proxy_composite_state(
            main_id,
            "GPU Drag 1",
            ScreenRect::new(100, 100, 260, 140),
            true,
            gpu_content_1,
        );
        assert!(
            coord
                .registry()
                .get(proxy_id)
                .unwrap()
                .drag_proxy_bound_snapshot
                .is_some()
        );

        // 关闭第一次拖拽：协调器与窗口绑定字段立即清空，但共享快照 Arc 移交至 Renderer 延迟退役队列而非提前 Drop。
        coord.close_drag_proxy_ghost_window();
        assert!(coord.active_drag_proxy_content.is_none());
        assert!(coord.active_drag_proxy_shared_snapshot.is_none());
        assert!(coord.active_drag_proxy_source_snapshot.is_none());
        assert!(
            coord
                .registry()
                .get(proxy_id)
                .unwrap()
                .drag_proxy_bound_snapshot
                .is_none()
        );
        assert_eq!(
            weak_1.strong_count(),
            1,
            "shared_1 Arc must stay alive inside Renderer::deferred_shared_snapshot_arcs until fence retirement"
        );

        // 第二次拖拽使用全新 shared_2，彻底替换旧快照。
        let gpu_content_2 = crate::DragProxyContent::with_shared_snapshot(
            unbound_widgets::DragFeedbackHudSpec::tab_drag("GPU Drag 2"),
            Arc::clone(&shared_2),
            2,
        );
        coord.sync_drag_proxy_composite_state(
            main_id,
            "GPU Drag 2",
            ScreenRect::new(160, 140, 280, 160),
            true,
            gpu_content_2,
        );
        {
            let proxy_ctx = coord.registry().get(proxy_id).unwrap();
            let (bound_tex, _) = proxy_ctx
                .drag_proxy_bound_snapshot
                .as_ref()
                .expect("second drag must bind shared_2 on proxy window");
            assert!(Arc::ptr_eq(bound_tex, &shared_2));
            let runtime_content = proxy_ctx
                .runtime
                .drag_proxy_content()
                .expect("second drag must populate proxy runtime content");
            assert_eq!(runtime_content.preview_size, Vec2::new(160.0, 88.0));
        }
        drop(shared_2);

        coord.close_drag_proxy_ghost_window();
        assert_eq!(
            weak_2.strong_count(),
            1,
            "shared_2 Arc must also be retained in Renderer::deferred_shared_snapshot_arcs on close"
        );

        // 销毁双 Renderer 后，deferred_shared_snapshot_arcs 排空释放全部强引用，零泄漏。
        for wid in [proxy_id, main_id] {
            if let Some(ctx) = coord.registry_mut().get_mut(wid) {
                ctx.destroy_vulkan();
            }
        }
        assert_eq!(weak_1.strong_count(), 0);
        assert_eq!(weak_2.strong_count(), 0);
    }

    #[test]
    fn multi_window_open_tray_menu_appearance_sync_sets_request_redraw_and_refreshes_hidden_theme()
    {
        use std::sync::Arc;
        use unbound_platform::{
            MockTrayBackend, TrayConfig, TrayMenuAnchor, TrayMenuModel, TrayMenuNode, TrayThemeMode,
        };
        use unbound_theme::{AccentBrand, ProductPreset};

        struct TrayTestApp;
        impl Application for TrayTestApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &(), _: &mut ViewBuilder<'_>) {}
        }

        let mut coord = MultiWindowCoordinator::new(
            WindowConfig::default(),
            |_: WindowId, _: &WindowConfig| TrayTestApp,
        );
        let owner_id = WindowId(501);
        let prewarmed_id = WindowId(502);
        let backend = MockTrayBackend::new();

        let mut owner_ctx = WindowContext::new_boxed(TrayTestApp, &WindowConfig::default());
        owner_ctx
            .runtime
            .set_tray_backend(Arc::new(backend.clone()));
        owner_ctx.runtime.set_theme(ThemeKind::Light);
        owner_ctx.runtime.context_mut().preset = ProductPreset::Win11;
        owner_ctx.runtime.context_mut().accent = AccentBrand::Blue;
        owner_ctx.runtime.context_mut().follow_system_accent = true;
        let _ = owner_ctx
            .runtime
            .notify_system_accent_changed(unbound_math::Color::from_srgb8(0, 120, 212, 255));
        let _ = owner_ctx.sync_theme_driver_without_renderer();
        owner_ctx.set_pacer_visible(false);
        let (before_lut, before_dark) = owner_ctx
            .theme_driver
            .lut_for_tray_theme(TrayThemeMode::System);
        assert!(!before_dark);

        let tray_id = {
            let host_rc = owner_ctx.runtime.tray_host_handle();
            let mut host = host_rc.borrow_mut();
            host.mount(
                TrayConfig::new("MW Hidden Tray Test")
                    .with_menu(TrayMenuModel::new(vec![TrayMenuNode::action(1, "Show")])),
            )
            .expect("mount tray")
        };
        coord.registry_mut().insert(owner_id, owner_ctx);
        coord.tray_menu_host.bind_prewarmed_window(prewarmed_id);
        coord.tray_menu_owner = Some(owner_id);

        assert!(
            backend
                .simulate_context_menu(tray_id, TrayMenuAnchor::new((260, 260)))
                .is_some()
        );
        let reqs = coord
            .registry()
            .get(owner_id)
            .unwrap()
            .runtime
            .drain_custom_menu_requests();
        {
            let host_rc = coord
                .registry()
                .get(owner_id)
                .unwrap()
                .runtime
                .tray_host_handle();
            let host = host_rc.borrow();
            assert!(matches!(
                coord
                    .tray_menu_host
                    .present_request(&host, reqs[0].clone(), |_, _, _| Ok(())),
                crate::tray_menu_host::TrayCustomMenuPresentResult::PresentedCustom { .. }
            ));
        }

        // 预设已有排队中的 visible/outer_rect，确保外观同步只置 request_redraw 而不覆写既有字段。
        let rect = ScreenRect::new(40, 50, 200, 140);
        coord.pending_floating_live_syncs.insert(
            prewarmed_id,
            FloatingLiveSync {
                visible: Some(true),
                topmost: Some(true),
                click_through: Some(false),
                visual_stealth: None,
                visual_alpha: None,
                outer_rect: Some(rect),
                fullscreen: None,
                request_redraw: false,
            },
        );
        {
            let ctx = coord.registry_mut().get_mut(owner_id).unwrap();
            let _ = ctx
                .runtime
                .notify_system_accent_changed(unbound_math::Color::from_srgb8(232, 17, 35, 255));
            ctx.runtime.set_theme(ThemeKind::Dark);
        }

        coord.sync_open_tray_menu_appearance(owner_id, true);

        let syncs = coord.take_pending_floating_syncs();
        assert_eq!(syncs.len(), 1);
        assert_eq!(syncs[0].0, prewarmed_id);
        assert_eq!(syncs[0].1.visible, Some(true));
        assert_eq!(syncs[0].1.outer_rect, Some(rect));
        assert!(syncs[0].1.request_redraw);

        let (after_lut, after_dark) = coord
            .registry()
            .get(owner_id)
            .unwrap()
            .theme_driver
            .lut_for_tray_theme(TrayThemeMode::System);
        assert!(after_dark);
        assert_ne!(after_lut, before_lut);
    }

    #[test]
    fn multi_window_config_with_pipeline_cache_path_stores_custom_path() {
        let default_cfg = MultiWindowConfig::<TaggedApp>::with_host(
            crate::host_capabilities::HostProfile::DesktopApp,
            WindowConfig::default(),
        );
        assert!(default_cfg.pipeline_cache_path.is_none());

        let custom = std::path::PathBuf::from("custom_cache/vk_pipeline_cache.bin");
        let cfg = MultiWindowConfig::<TaggedApp>::with_host(
            crate::host_capabilities::HostProfile::DesktopApp,
            WindowConfig::default(),
        )
        .with_pipeline_cache_path(custom.clone());
        assert_eq!(cfg.pipeline_cache_path, Some(custom));
    }

    #[test]
    fn gpu_recovery_admission_aborts_on_rtss_or_residual_strong_refs() {
        assert_eq!(
            evaluate_gpu_recovery_admission(false, 1),
            GpuRecoveryAdmission::AllowConservativeRebuild
        );
        assert_eq!(
            evaluate_gpu_recovery_admission(false, 0),
            GpuRecoveryAdmission::AllowConservativeRebuild
        );
        assert_eq!(
            evaluate_gpu_recovery_admission(true, 1),
            GpuRecoveryAdmission::AbortRtssLayerConflict
        );
        assert_eq!(
            evaluate_gpu_recovery_admission(true, 3),
            GpuRecoveryAdmission::AbortRtssLayerConflict
        );
        assert_eq!(
            evaluate_gpu_recovery_admission(false, 2),
            GpuRecoveryAdmission::AbortResidualStrongRefs {
                remaining_strong_count: 2,
            }
        );
    }

    #[test]
    fn gpu_recovery_gate_never_invokes_rebuild_when_rtss_loaded_or_refs_remain() {
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicUsize, Ordering};

        // 1. RTSS 注入态：即便旧设备仅剩唯一引用，也严禁调用 destroy_old 或 rebuild，
        // 防止在已丢失设备上触发内核态驱动死锁（destroy_old 与 vkCreateDevice 次数均严格为 0）。
        let destroyed = Arc::new(AtomicUsize::new(0));
        let destroyed_rtss = Arc::clone(&destroyed);
        let rebuilds = AtomicUsize::new(0);
        let rtss_res = run_gpu_recovery_gate(
            Some(Arc::new(42_u32)),
            true,
            move |_| {
                destroyed_rtss.fetch_add(1, Ordering::SeqCst);
            },
            || -> Result<(), String> {
                rebuilds.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        );
        assert_eq!(rebuilds.load(Ordering::SeqCst), 0);
        assert_eq!(destroyed.load(Ordering::SeqCst), 0);
        match rtss_res {
            Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker { summary, detail }) => {
                assert!(summary.contains(RTSS_VULKAN_LAYER_MODULE));
                assert!(detail.contains(RTSS_VULKAN_LAYER_MODULE));
            }
            other => panic!("expected RTSS circuit breaker error, got {other:?}"),
        }

        // 2. 清理后仍残留外部强引用（strong_count == 2）：严禁销毁旧设备，也严禁调用 rebuild。
        let leaked = Arc::new(99_u32);
        let held_by_caller = Arc::clone(&leaked);
        let destroyed_refs = Arc::new(AtomicUsize::new(0));
        let destroyed_refs_closure = Arc::clone(&destroyed_refs);
        let rebuilds_refs = AtomicUsize::new(0);
        let refs_res = run_gpu_recovery_gate(
            Some(leaked),
            false,
            move |_| {
                destroyed_refs_closure.fetch_add(1, Ordering::SeqCst);
            },
            || -> Result<(), String> {
                rebuilds_refs.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        );
        assert_eq!(rebuilds_refs.load(Ordering::SeqCst), 0);
        assert_eq!(destroyed_refs.load(Ordering::SeqCst), 0);
        assert_eq!(Arc::strong_count(&held_by_caller), 1);
        assert!(matches!(
            refs_res,
            Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker { .. })
        ));
        drop(held_by_caller);

        // 3. 非 RTSS 且旧设备唯一引用：先在后台线程彻底销毁旧设备，再精确执行 1 次保守重建。
        let events = Arc::new(Mutex::new(Vec::new()));
        let events_destroy = Arc::clone(&events);
        let events_rebuild = Arc::clone(&events);
        let ok_res = run_gpu_recovery_gate(
            Some(Arc::new(7_u32)),
            false,
            move |old| {
                events_destroy
                    .lock()
                    .unwrap()
                    .push(format!("destroy:{old}"));
            },
            || {
                events_rebuild.lock().unwrap().push("rebuild".to_string());
                Ok("rebuilt")
            },
        );
        assert_eq!(ok_res, Ok("rebuilt"));
        assert_eq!(*events.lock().unwrap(), vec!["destroy:7", "rebuild"]);
    }

    #[test]
    fn gpu_recovery_gate_trips_circuit_breaker_without_rebuild_when_destroy_times_out() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::{Duration, Instant};

        let (release_tx, release_rx) = std::sync::mpsc::sync_channel::<()>(1);
        let (started_tx, started_rx) = std::sync::mpsc::sync_channel::<()>(1);
        let rebuilds = AtomicUsize::new(0);
        let start = Instant::now();

        let res = run_gpu_recovery_gate_with_timeout(
            Some(Arc::new(101_u32)),
            false,
            Duration::from_millis(60),
            move |_| {
                let _ = started_tx.send(());
                let _ = release_rx.recv();
            },
            || -> Result<(), String> {
                rebuilds.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        );

        let elapsed = start.elapsed();
        assert!(
            started_rx.recv_timeout(Duration::from_secs(1)).is_ok(),
            "background destroy thread should have started"
        );
        // 唤醒被模拟挂死的后台销毁线程，避免单元测试进程退出时残留阻塞线程。
        let _ = release_tx.send(());

        assert_eq!(rebuilds.load(Ordering::SeqCst), 0);
        assert!(
            elapsed < Duration::from_secs(2),
            "timeout gate should detach promptly instead of blocking, elapsed={elapsed:?}"
        );
        match res {
            Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker { summary, detail }) => {
                assert!(summary.contains("timed out"));
                assert!(detail.contains("60ms"));
            }
            other => panic!("expected UnrecoverableCircuitBreaker on timeout, got {other:?}"),
        }
    }

    #[test]
    fn gpu_recovery_gate_allows_single_rebuild_when_background_destroy_finishes_within_timeout() {
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        let events = Arc::new(Mutex::new(Vec::new()));
        let events_destroy = Arc::clone(&events);
        let events_rebuild = Arc::clone(&events);
        let rebuilds = AtomicUsize::new(0);

        let res = run_gpu_recovery_gate_with_timeout(
            Some(Arc::new(202_u32)),
            false,
            Duration::from_millis(500),
            move |old| {
                std::thread::sleep(Duration::from_millis(15));
                events_destroy
                    .lock()
                    .unwrap()
                    .push(format!("destroy:{old}"));
            },
            || {
                rebuilds.fetch_add(1, Ordering::SeqCst);
                events_rebuild.lock().unwrap().push("rebuild".to_string());
                Ok("recovered")
            },
        );

        assert_eq!(res, Ok("recovered"));
        assert_eq!(rebuilds.load(Ordering::SeqCst), 1);
        assert_eq!(*events.lock().unwrap(), vec!["destroy:202", "rebuild"]);
    }

    #[test]
    fn gpu_recovery_gate_trips_circuit_breaker_without_rebuild_when_destroy_thread_panics() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        let rebuilds = AtomicUsize::new(0);
        let res = run_gpu_recovery_gate_with_timeout(
            Some(Arc::new(303_u32)),
            false,
            Duration::from_millis(500),
            |_| {
                panic!("simulated destroy panic");
            },
            || -> Result<(), String> {
                rebuilds.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        );

        assert_eq!(rebuilds.load(Ordering::SeqCst), 0);
        assert!(matches!(
            res,
            Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker { .. })
        ));
    }

    #[test]
    fn conservative_recovery_policy_and_gpu_config_enforce_single_attempt_and_strip_present_exts() {
        let policy = conservative_recovery_policy();
        assert_eq!(policy.max_attempts, 1);

        let cfg = conservative_recovery_gpu_config(
            vec!["VK_KHR_surface".to_string()],
            Some(std::path::PathBuf::from("cache.bin")),
        );
        assert!(
            cfg.pipeline_cache_path.is_none(),
            "conservative recovery config must skip disk pipeline cache after DeviceLost"
        );
        for stripped in unbound_gpu::device::CONSERVATIVE_RECOVERY_STRIPPED_PRESENT_EXTENSIONS {
            assert!(
                !cfg.device_extensions.iter().any(|e| e == stripped),
                "recovery config must omit {stripped}"
            );
        }
        assert!(
            cfg.device_extensions
                .iter()
                .any(|e| e == "VK_KHR_swapchain")
        );
    }
    #[test]
    fn recovery_gpu_rebuild_returns_ok_within_timeout() {
        use std::time::Duration;

        let res = create_recovery_gpu_with_timeout::<u32, &'static str, _>(
            Duration::from_millis(500),
            || Ok(42),
        );
        assert_eq!(res, Ok(42));
    }

    #[test]
    fn recovery_gpu_rebuild_trips_circuit_breaker_on_timeout() {
        use std::sync::{Arc, Barrier};
        use std::time::Duration;

        let started = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let started_bg = Arc::clone(&started);
        let release_bg = Arc::clone(&release);

        let res = create_recovery_gpu_with_timeout::<u32, &'static str, _>(
            Duration::from_millis(30),
            move || {
                started_bg.wait();
                release_bg.wait();
                Ok(7)
            },
        );
        started.wait();
        release.wait();

        assert!(matches!(
            res,
            Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker { .. })
        ));
    }

    #[test]
    fn recovery_gpu_rebuild_trips_circuit_breaker_on_panic() {
        use std::time::Duration;

        let res = create_recovery_gpu_with_timeout::<u32, &'static str, _>(
            Duration::from_millis(500),
            || -> Result<u32, &'static str> {
                panic!("simulated vkCreateDevice panic");
            },
        );
        assert!(matches!(
            res,
            Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker { .. })
        ));
    }

    #[test]
    fn pre_gpu_recovery_hook_runs_during_cleanup_and_clears_framework_holders() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let hook_calls = Arc::new(AtomicUsize::new(0));
        let hook_calls_clone = Arc::clone(&hook_calls);

        let cfg = MultiWindowConfig::<TaggedApp>::with_host(
            crate::host_capabilities::HostProfile::DesktopApp,
            WindowConfig::default(),
        )
        .with_on_before_gpu_recovery(move || {
            hook_calls_clone.fetch_add(1, Ordering::SeqCst);
        });
        assert!(cfg.on_before_gpu_recovery.is_some());

        let mut coord = MultiWindowCoordinator::new(
            WindowConfig::default(),
            |id: WindowId, _: &WindowConfig| TaggedApp {
                window_id: id,
                events: Vec::new(),
            },
        );
        coord.on_before_gpu_recovery = cfg.on_before_gpu_recovery;
        coord.tray_menu_shown = true;
        coord.tray_menu_dirty = true;
        coord.pending_devtools_creations.push_back(WindowId(1));

        let (before, after) = coord.cleanup_all_shared_gpu_holders();
        assert_eq!(before, 0);
        assert_eq!(after, 0);
        assert_eq!(hook_calls.load(Ordering::SeqCst), 1);
        assert!(!coord.tray_menu_shown);
        assert!(!coord.tray_menu_dirty);
        assert!(coord.pending_devtools_creations.is_empty());
    }

    #[test]
    fn abandon_all_shared_gpu_holders_runs_hook_and_clears_framework_state_without_vulkan_calls() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let hook_calls = Arc::new(AtomicUsize::new(0));
        let hook_calls_clone = Arc::clone(&hook_calls);

        let cfg = MultiWindowConfig::<TaggedApp>::with_host(
            crate::host_capabilities::HostProfile::DesktopApp,
            WindowConfig::default(),
        )
        .with_on_before_gpu_recovery(move || {
            hook_calls_clone.fetch_add(1, Ordering::SeqCst);
        });

        let mut coord = MultiWindowCoordinator::new(
            WindowConfig::default(),
            |id: WindowId, _: &WindowConfig| TaggedApp {
                window_id: id,
                events: Vec::new(),
            },
        );
        coord.on_before_gpu_recovery = cfg.on_before_gpu_recovery;
        coord.tray_menu_shown = true;
        coord.tray_menu_dirty = true;
        coord.pending_devtools_creations.push_back(WindowId(1));

        let (before, after) = coord.abandon_all_shared_gpu_holders();
        assert_eq!(before, 0);
        assert_eq!(after, 0);
        assert_eq!(hook_calls.load(Ordering::SeqCst), 1);
        assert!(!coord.tray_menu_shown);
        assert!(!coord.tray_menu_dirty);
        assert!(coord.pending_devtools_creations.is_empty());
    }

    #[test]
    fn device_lost_origin_formats_all_stages_window_and_frame_for_breadcrumbs_and_fault_detail() {
        let cases = [
            (
                DeviceLostStage::WaitForPreviousFrame,
                "wait_for_previous_frame",
            ),
            (DeviceLostStage::ExternalTextureOps, "external_texture_ops"),
            (
                DeviceLostStage::ManagedExternalTextureOps,
                "managed_external_texture_ops",
            ),
            (DeviceLostStage::VideoSurfaceOps, "video_surface_ops"),
            (
                DeviceLostStage::SyncCustomViewports,
                "sync_custom_viewports",
            ),
            (DeviceLostStage::AtlasUploads, "atlas_uploads"),
            (DeviceLostStage::Acquire, "acquire"),
            (DeviceLostStage::Render, "render"),
            (DeviceLostStage::Present, "present"),
        ];
        for (stage, expected_name) in cases {
            assert_eq!(stage.as_str(), expected_name);
            let origin = DeviceLostOrigin {
                stage,
                window_id: WindowId(7),
                frame: 14_470,
            };
            let crumb = origin.breadcrumb_detail("multi_window_device_lost");
            assert!(crumb.contains("multi_window_device_lost"));
            assert!(crumb.contains(expected_name));
            assert!(crumb.contains("WindowId(7)"));
            assert!(crumb.contains("14470"));

            let fault = origin.fault_detail("VK_ERROR_DEVICE_LOST");
            assert!(fault.contains("VK_ERROR_DEVICE_LOST"));
            assert!(fault.contains(expected_name));
            assert!(fault.contains("WindowId(7)"));
            assert!(fault.contains("14470"));
        }
    }

    #[test]
    fn rtss_recovery_abort_report_includes_exclusion_guidance_and_preserves_zero_rebuild() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let rebuilds = AtomicUsize::new(0);
        let res = run_gpu_recovery_gate(
            Some(Arc::new(1_u32)),
            true,
            |_| {},
            || -> Result<(), String> {
                rebuilds.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        );
        assert_eq!(rebuilds.load(Ordering::SeqCst), 0);
        match res {
            Err(SharedGpuRecoveryError::UnrecoverableCircuitBreaker { summary, detail }) => {
                assert!(summary.contains(RTSS_VULKAN_LAYER_MODULE));
                assert!(summary.contains("RivaTuner Statistics Server"));
                assert!(summary.contains("Application Detection Level = None"));
                assert!(detail.contains(RTSS_VULKAN_LAYER_MODULE));
                assert!(detail.contains("Application Detection Level = None"));
            }
            other => panic!("expected RTSS circuit breaker error, got {other:?}"),
        }
    }

    #[test]
    fn record_gpu_runtime_metadata_updates_crash_metadata_with_rtss_state() {
        record_gpu_runtime_metadata("NVIDIA GeForce RTX 5070", true);
        let meta = crate::crash::runtime_metadata();
        assert_eq!(meta.gpu_backend.as_deref(), Some("Vulkan"));
        assert_eq!(meta.gpu_adapter.as_deref(), Some("NVIDIA GeForce RTX 5070"));
        assert_eq!(meta.extra.as_deref(), Some("rtss_layer_loaded=true"));

        record_gpu_runtime_metadata("AMD Radeon RX 7900", false);
        let clean = crate::crash::runtime_metadata();
        assert_eq!(clean.gpu_backend.as_deref(), Some("Vulkan"));
        assert_eq!(clean.gpu_adapter.as_deref(), Some("AMD Radeon RX 7900"));
        assert_eq!(clean.extra.as_deref(), Some("rtss_layer_loaded=false"));
    }

    #[test]
    fn multi_window_coordinator_broadcasts_loading_feedback_policy_to_all_windows() {
        struct LoadingBroadcastApp;
        impl crate::Application for LoadingBroadcastApp {
            type State = ();
            fn init(&mut self, _: &mut crate::AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: crate::AppEvent,
                _: &mut crate::AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let main_cfg = WindowConfig::default();
        let mut coord =
            MultiWindowCoordinator::new(main_cfg.clone(), |_: WindowId, _: &WindowConfig| {
                LoadingBroadcastApp
            });
        let win1 = WindowId(1);
        let win2 = WindowId(2);
        coord.register_headless_window(win1, main_cfg.clone());
        coord.register_headless_window(win2, main_cfg);

        coord.apply_loading_feedback_settings_all(&unbound_theme::LoadingFeedbackSettings {
            delay_ms: 700,
            min_visible_ms: 250,
        });
        let expected = unbound_theme::LoadingFeedbackPolicy::new(700, 250);
        assert_eq!(
            coord
                .registry()
                .get(win1)
                .expect("win1")
                .runtime
                .loading_feedback_policy(),
            expected
        );
        assert_eq!(
            coord
                .registry()
                .get(win2)
                .expect("win2")
                .runtime
                .loading_feedback_policy(),
            expected
        );
    }

    #[test]
    fn multi_window_apply_startup_warmup_syncs_dcomp_and_deferred_show_into_primary_config() {
        struct WarmupSyncApp;
        impl crate::Application for WarmupSyncApp {
            type State = ();
            fn init(&mut self, _: &mut crate::AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: crate::AppEvent,
                _: &mut crate::AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let initial_cfg = WindowConfig {
            visible: true,
            win32_no_redirection_bitmap: false,
            ..Default::default()
        };
        let mut coord = MultiWindowCoordinator::new_with_host(
            initial_cfg,
            crate::host_capabilities::HostCapabilities::desktop_app(),
            |_: WindowId, _: &WindowConfig| WarmupSyncApp,
        );
        let warmup = crate::startup_warmup::WindowedStartupWarmup {
            startup_trace: crate::startup_trace::StartupTrace::disabled(),
            preloaded_font_db: None,
            preloaded_gpu: None,
            preloaded_gpu_ready: None,
            deferred_show: true,
            win32_dcomp_window_enabled: true,
        };
        coord.apply_startup_warmup(warmup);

        assert!(coord.primary_deferred_show);
        assert!(!coord.primary_config.visible);
        assert!(coord.primary_config.win32_no_redirection_bitmap);
        assert!(
            crate::win32_dcomp_bridge::should_enable_win32_no_redirection_bitmap(
                &coord.primary_config,
                coord.primary_config.win32_no_redirection_bitmap,
            ),
            "coordinator primary_config must retain Win32DComp flag so attach_window_gpu binds DirectComposition"
        );
    }

    #[test]
    fn prepare_multi_window_coordinator_keeps_platform_and_coordinator_primary_config_in_sync() {
        struct PrepareSyncApp;
        impl crate::Application for PrepareSyncApp {
            type State = ();
            fn init(&mut self, _: &mut crate::AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: crate::AppEvent,
                _: &mut crate::AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, _: &mut ViewBuilder<'_>) {}
        }

        let desktop_cfg = MultiWindowConfig::with_host(
            crate::host_capabilities::HostProfile::DesktopApp,
            WindowConfig {
                visible: true,
                ..Default::default()
            },
        );
        let (platform_cfg, coord) = prepare_multi_window_coordinator(
            desktop_cfg,
            |_: WindowId, _: &WindowConfig| PrepareSyncApp,
            crate::launch::LaunchOptions::default(),
            crate::startup_trace::StartupTrace::disabled(),
        );
        assert!(!platform_cfg.visible);
        assert_eq!(coord.primary_config.visible, platform_cfg.visible);
        assert_eq!(
            coord.primary_config.win32_no_redirection_bitmap,
            platform_cfg.win32_no_redirection_bitmap
        );
        assert!(coord.primary_deferred_show);

        let bare_cfg = MultiWindowConfig::with_host(
            crate::host_capabilities::HostProfile::BareSurface,
            WindowConfig {
                visible: true,
                ..Default::default()
            },
        );
        let (bare_platform_cfg, bare_coord) = prepare_multi_window_coordinator(
            bare_cfg,
            |_: WindowId, _: &WindowConfig| PrepareSyncApp,
            crate::launch::LaunchOptions::default(),
            crate::startup_trace::StartupTrace::disabled(),
        );
        assert!(bare_platform_cfg.visible);
        assert_eq!(bare_coord.primary_config.visible, bare_platform_cfg.visible);
        assert_eq!(
            bare_coord.primary_config.win32_no_redirection_bitmap,
            bare_platform_cfg.win32_no_redirection_bitmap
        );
        assert!(!bare_coord.primary_deferred_show);
    }
}
