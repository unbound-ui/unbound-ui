//! 跨平台原生窗口后端契约与共享运行时辅助。
//!
//! 定义引擎侧回调接口 [`PlatformApp`]、循环控制枚举 [`Flow`]、跨平台窗口运行器
//! [`PlatformWindow`] 以及被 Win32 / Wayland / X11 三端共享的事件合并、捕获隔离与
//! 运行期同步辅助函数。原生后端实现分别位于：
//! - Windows：[`crate::win32_backend`]
//! - Linux Wayland：[`crate::wayland_backend`]
//! - Linux X11：[`crate::x11_backend`]
//!
//! 为保持跨 crate 与仓内既有调用路径零破坏，本模块对已迁出的 Win32 公开符号保留重导出。

use std::sync::Arc;
use std::time::Instant;

use crate::a11y_platform::PlatformA11y;
use crate::native_window::NativeWindow;
use crate::window::{PlatformError, PlatformEvent, PlatformState, WindowConfig};

#[cfg(all(test, target_os = "windows"))]
pub(crate) use crate::win32_backend::compute_window_style;
pub use crate::win32_backend::{
    CancelModePlan, MK_LBUTTON_MASK, MK_MBUTTON_MASK, MK_RBUTTON_MASK, MK_TRACKED_BUTTONS_MASK,
    MK_XBUTTON1_MASK, MK_XBUTTON2_MASK, MouseMoveHealPlan, WIN32_PBT_APMRESUMEAUTOMATIC,
    WIN32_PBT_APMRESUMECRITICAL, WIN32_PBT_APMRESUMESUSPEND, WIN32_PBT_APMSUSPEND,
    WIN32_SIZE_MAXIMIZED, WIN32_SIZE_MINIMIZED, WIN32_SIZE_RESTORED, WIN32_WTS_CONSOLE_DISCONNECT,
    WIN32_WTS_REMOTE_DISCONNECT, WIN32_WTS_SESSION_LOCK, WIN32_WTS_SESSION_LOGOFF,
    WIN32_WTS_SESSION_UNLOCK, Win32NcMinButtonAction, Win32SizeTransition,
    classify_power_broadcast, classify_wts_session_change, enqueue_win32_size_event,
    is_alt_space_sys_command, resolve_cancel_mode_action, resolve_mouse_move_heal,
    resolve_win32_nc_min_button_action, should_attach_win32_a11y_before_show,
    should_check_locale_format_for_message, should_show_no_activate,
    should_suppress_mouse_activate, should_swallow_sys_command, should_swallow_sys_key_up,
    update_cached_date_time_format,
};

/// 引擎期望平台下一步执行的操作。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Flow {
    /// 继续运行事件循环。
    Continue,
    /// 关闭窗口并结束事件循环。
    Exit,
}

/// 平台层的引擎侧回调接口。
///
/// 该 trait 刻意保持精简：平台层负责帧时序与缩放策略，应用层负责场景逻辑。
/// 将跨窗口运行期同步状态按固定无闪烁顺序应用到目标原生窗口。
///
/// 当 `visible == Some(true)` 时严格按 `set_outer_rect` -> `set_visible_no_activate(true)`
/// -> `request_redraw()` 执行，确保 `SW_HIDE` 休眠窗 0ms 就位唤醒。
pub fn apply_floating_live_sync(window: &NativeWindow, sync: crate::floating::FloatingLiveSync) {
    let mut redraw_requested = false;
    if let Some(fullscreen) = sync.fullscreen {
        window.set_fullscreen(fullscreen);
    }
    if let Some(topmost) = sync.topmost {
        window.set_always_on_top(topmost);
    }
    if let Some(click_through) = sync.click_through {
        window.set_click_through(click_through);
    }
    if let Some(visual_stealth) = sync.visual_stealth {
        window.set_visual_stealth(visual_stealth);
        if !visual_stealth {
            window.request_redraw();
            redraw_requested = true;
        }
    }
    if let Some(visual_alpha) = sync.visual_alpha {
        window.set_visual_opacity(f32::from(visual_alpha) / 255.0);
        if visual_alpha == 255 {
            window.request_redraw();
            redraw_requested = true;
        }
    }
    if let Some(rect) = sync.outer_rect {
        window.set_outer_rect(rect);
    }
    if let Some(visible) = sync.visible {
        window.set_visible_no_activate(visible);
        if visible {
            window.request_redraw();
            redraw_requested = true;
        }
    }
    if sync.request_redraw && !redraw_requested {
        window.request_redraw();
    }
}

/// 将跨窗口内容护盾与 `CloakBeforeReveal` 运行期同步载荷立即落地至目标原生窗口与节拍器状态。
///
/// 在事件泵每轮末尾由平台后端与 [`apply_floating_live_sync`] 一同派发，确保静止/挂起的副窗与
/// 幽灵窗在无 OS 输入事件时也能立即完成 0ms 同步 Cloak 瞬隐或解除挂起进入隐身首帧呈像。
pub fn apply_content_shield_live_sync(
    window: &NativeWindow,
    state: &mut PlatformState,
    sync: &crate::content_shield::PendingShieldLiveSync,
) {
    let now = Instant::now();
    if let Some(policy) = sync.policy {
        window.set_content_shield_policy(policy);
    }
    if let Some(spec) = sync.iconic_spec {
        window.set_iconic_placeholder_spec(spec);
    }
    if let Some(active) = sync.active {
        let iconic_was_enabled = window.is_iconic_representation_enabled();
        let was_active_or_iconic = iconic_was_enabled || sync.cloak_and_mark_needs_clean_present;
        let inactive_or_obscured = sync.cloak_and_mark_needs_clean_present
            || !state.visible
            || state.minimized
            || state.occluded
            || state.pacer.is_suspended()
            || window.is_minimized();
        let mut touched_shield = false;

        if active {
            touched_shield = true;
            let _ = window.set_iconic_representation(true, sync.iconic_spec);
            let _ = window.invalidate_iconic_bitmaps();
            if inactive_or_obscured {
                window.set_dwm_cloaked(true);
                window.set_needs_clean_present_before_uncloak(true);
            }
        } else if was_active_or_iconic && inactive_or_obscured {
            // 不变量 2：不可见/遮挡/挂起态从已激活或 Iconic 态失活时，自动补挂 Cloak 与待净帧门控并保持 Iconic 占位。
            touched_shield = true;
            window.set_dwm_cloaked(true);
            window.set_needs_clean_present_before_uncloak(true);
            if iconic_was_enabled {
                let _ = window.invalidate_iconic_bitmaps();
            }
        } else if window.needs_clean_present_before_uncloak()
            || window.is_dwm_cloaked()
            || sync.immediate_cloak_hide
            || sync.arm_cloaked_reveal.is_some()
        {
            // 不变量 1：待净帧门控或隐身过渡期内禁止提前撤除 Iconic，延迟至干净帧呈像并解除 Cloak 后自动关闭。
            touched_shield = was_active_or_iconic && !sync.immediate_cloak_hide;
        } else if iconic_was_enabled {
            // 不变量 3：前台正常可见、未隐身且无待净帧门控时正常撤除 Iconic 占位并请求重绘。
            touched_shield = true;
            let _ = window.set_iconic_representation(false, None);
        }

        if touched_shield && !sync.immediate_cloak_hide {
            state.pacer.request_immediate(now);
            window.request_redraw();
        }
    }
    if sync.immediate_cloak_hide {
        window.set_dwm_cloaked(true);
        window.set_needs_clean_present_before_uncloak(true);
        if sync.active == Some(true)
            || window
                .content_shield_policy()
                .enable_iconic_placeholder_on_trigger
        {
            let _ = window.set_iconic_representation(true, sync.iconic_spec);
            let _ = window.invalidate_iconic_bitmaps();
        }
        window.set_visible(false);
        state.visible = false;
        state.pacer.set_visible(false);
        state.pacer.set_animating(false);
        state.occlusion.set_visible(false);
    } else if sync.arm_cloaked_reveal.is_some() {
        window.set_dwm_cloaked(true);
        window.set_needs_clean_present_before_uncloak(true);
        if !state.visible || state.minimized || window.is_minimized() {
            window.set_visible_no_activate(true);
        }
        state.visible = true;
        state.occluded = false;
        state.minimized = false;
        state.pacer.set_visible(true);
        state.pacer.set_occluded(false);
        state.pacer.set_minimized(false);
        state.occlusion.set_visible(true);
        state.pacer.request_immediate(now);
        window.request_redraw();
    }
}

pub trait PlatformApp {
    /// 窗口已就绪，应用可创建渲染器。
    fn resumed(&mut self, state: &mut PlatformState, window: &NativeWindow);

    /// 发生了平台事件。
    fn event(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        event: PlatformEvent,
    ) -> Flow;

    /// 绘制一帧。
    ///
    /// 在事件循环空闲点调用，此时所有待处理事件已派发完毕。
    /// 应用在此获取交换链图像、执行渲染并提交呈现。
    fn frame(&mut self, state: &mut PlatformState, window: &NativeWindow) -> Flow;

    /// 窗口已隐藏；渲染器必须停止绘制。
    fn suspended(&mut self, state: &mut PlatformState) {
        let _ = state;
    }

    /// 待发布的无障碍语义增量（若应用发布了更新）。
    fn accessibility_update(&mut self) -> Option<accesskit::TreeUpdate> {
        None
    }

    /// 按窗口维度的待发布无障碍语义增量（多窗场景默认回退至 [`Self::accessibility_update`]）。
    fn accessibility_update_for_window(
        &mut self,
        window: &NativeWindow,
    ) -> Option<accesskit::TreeUpdate> {
        let _ = window;
        self.accessibility_update()
    }

    /// 辅助技术请求执行某个动作。
    fn accessibility_action(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        request: crate::a11y_bridge::A11yRequest,
    ) -> Flow {
        let _ = (state, window, request);
        Flow::Continue
    }

    /// 辅助窗口已创建，可创建其独立渲染表面。
    fn window_created(&mut self, state: &mut PlatformState, window: &NativeWindow) {
        self.resumed(state, window);
    }

    /// 辅助窗口即将关闭；释放其相关资源。
    fn window_closing(&mut self, window: &NativeWindow) {
        let _ = window;
    }

    /// 请求平台打开另一个窗口。
    fn take_window_request(&mut self) -> Option<WindowConfig> {
        None
    }

    /// 排空本帧需要由平台显式关闭并销毁原生句柄的应用窗口 ID 列表。
    fn take_window_close_requests(&mut self) -> Vec<crate::windows::WindowId> {
        Vec::new()
    }

    /// 排空本轮事件泵末尾需要跨窗口同步到目标原生窗口的运行期状态。
    fn take_pending_floating_syncs(
        &mut self,
    ) -> Vec<(crate::windows::WindowId, crate::floating::FloatingLiveSync)> {
        Vec::new()
    }

    /// 排空本轮事件泵末尾需要跨窗口同步到目标原生窗口的内容护盾与 `CloakBeforeReveal` 状态。
    fn take_pending_shield_syncs(
        &mut self,
    ) -> Vec<(
        crate::windows::WindowId,
        crate::content_shield::PendingShieldLiveSync,
    )> {
        Vec::new()
    }

    /// 排空本轮事件泵末尾需要激活并置顶到前台的目标原生窗口 ID 列表。
    fn take_pending_window_activations(&mut self) -> Vec<crate::windows::WindowId> {
        Vec::new()
    }

    /// 排空本帧需要同步（创建或重定位）的越界原生弹出窗请求。
    fn take_popup_sync_requests(&mut self) -> Vec<(u64, crate::popup_host::PopupWindowConfig)> {
        Vec::new()
    }

    /// 排空本帧需要显式关闭的原生弹出窗 ID 列表。
    fn take_popup_close_requests(&mut self) -> Vec<u64> {
        Vec::new()
    }

    /// 当应用即使在无输入时也需要唤醒事件循环的时间点。
    fn next_wake(&self) -> Option<Instant> {
        None
    }

    /// 向应用交付一个可唤醒休眠事件循环的回调。
    fn attach_waker(&mut self, waker: Arc<dyn Fn() + Send + Sync>) {
        let _ = waker;
    }

    /// 查询进程级拖拽仲裁器当前是否处于激活态（`ActiveDragKind != None`）。
    ///
    /// 供管理员模式 30ms 非侵入式外部拖入悬停轮询执行双门禁检查，避免内部拖拽期间误触发外部提示。
    fn is_internal_drag_active(&self) -> bool {
        false
    }

    /// 管理员降级模式下由 30ms 非侵入式悬停轮询检测到的外部拖拽悬停变化回调。
    fn on_elevated_drag_hover(
        &mut self,
        window: &NativeWindow,
        hovering: bool,
        cursor_screen: (i32, i32),
    ) {
        let _ = (window, hovering, cursor_screen);
    }

    /// 收到跨程序拖入的单一权威事件（携带完整 OS 协议上下文与多形态载荷）时的结构化回调。
    fn on_inbound_drag_payload(
        &mut self,
        window: &NativeWindow,
        event: &crate::drag_bridge::InboundDragEvent,
    ) {
        let _ = (window, event);
    }
}

/// 比较最新修饰键与缓存状态：仅在发生变化时更新缓存并返回 [`PlatformEvent::ModifiersChanged`]。
///
/// 供 Win32 后端在键盘事件、鼠标按键事件及窗口获焦前按消息队列同步修饰键，
/// 避免跨窗口切换期间修饰键变更导致的状态陈旧或粘滞。
#[must_use]
pub fn sync_modifiers_if_changed(
    cached: &mut crate::window::Modifiers,
    current: crate::window::Modifiers,
) -> Option<PlatformEvent> {
    if current != *cached {
        *cached = current;
        Some(PlatformEvent::ModifiersChanged(current))
    } else {
        None
    }
}

/// 纯逻辑判定是否应拦截并抑制 `WM_MOUSELEAVE` / `WM_NCMOUSELEAVE` 假性离窗事件。
///
/// 拖拽期或鼠标按键按下持有原生 `SetCapture` 时，指针快速移出窗口客户区会触发系统离窗通知；
/// 若将其翻译为离窗事件会错误中断拖拽，因此只要窗口仍持有捕获或指针仍在客户区内均予以拦截。
#[must_use]
pub const fn should_suppress_mouse_leave(has_capture: bool, inside_client: bool) -> bool {
    has_capture || inside_client
}

/// 纯逻辑判定 `WM_NCMOUSELEAVE` 是否应派发 `(-1.0, -1.0)` 离窗哨兵坐标。
///
/// 当光标从自定义标题栏或非客户区边框移入客户区时，`inside_client` 为真，必须抑制假性离窗哨兵，
/// 避免查看器/放大镜等指针消费者把 `(-1.0, -1.0)` 误判为真实光标位置引发单帧跳变。
pub const fn should_emit_nc_mouse_leave_sentinel(has_capture: bool, inside_client: bool) -> bool {
    !should_suppress_mouse_leave(has_capture, inside_client)
}

/// 纯逻辑判定收到 `WM_CAPTURECHANGED` 时是否应向事件队列派发 [`PlatformEvent::CaptureLost`]。
///
/// 当本窗口在 `WM_*BUTTONUP` 路径主动调用 `ReleaseCapture()` 时，Win32 会同步重入
/// `WM_CAPTURECHANGED`；此时属于正常松手而非捕获被抢占，不应误发 `CaptureLost`。
/// 若新捕获句柄仍是当前窗口自身同样不视为丢失捕获。
#[must_use]
pub const fn should_emit_capture_lost(releasing_self: bool, new_capture_is_self: bool) -> bool {
    !releasing_self && !new_capture_is_self
}

/// 纯逻辑判定收到 `WM_CAPTURECHANGED` 时是否应派发 [`PlatformEvent::CaptureLost`]（含外拖隔离态）。
///
/// 当线程正在执行原生外拖（`DoDragDrop`）前的 `ReleaseCapture()` 或处于模态外拖循环中时，
/// `outbound_drag_isolated` 为 `true`，此时由外拖交接触发的 `WM_CAPTURECHANGED` 属于正常捕获交接，
/// 绝不应向应用派发 `CaptureLost` 误杀正在进行的拖拽会话。
#[must_use]
pub const fn should_emit_capture_lost_with_drag(
    releasing_self: bool,
    new_capture_is_self: bool,
    outbound_drag_isolated: bool,
) -> bool {
    !outbound_drag_isolated && should_emit_capture_lost(releasing_self, new_capture_is_self)
}

std::thread_local! {
    /// 当前 UI 线程是否处于原生外拖（`DoDragDrop`）捕获隔离窗口内的嵌套深度计数。
    static OUTBOUND_DRAG_CAPTURE_ISOLATION_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// 原生外拖捕获隔离 RAII 守卫：在 `ReleaseCapture()` 与 `DoDragDrop` 模态循环期间隔离
/// `WM_CAPTURECHANGED` -> [`PlatformEvent::CaptureLost`]，退出或 panic unwind 时自动恢复。
#[derive(Debug)]
pub struct OutboundDragCaptureIsolationGuard {
    _private: (),
}

impl Drop for OutboundDragCaptureIsolationGuard {
    fn drop(&mut self) {
        OUTBOUND_DRAG_CAPTURE_ISOLATION_DEPTH.with(|depth| {
            depth.set(depth.get().saturating_sub(1));
        });
    }
}

/// 进入原生外拖捕获隔离窗口（支持同线程重入嵌套）。
#[must_use]
pub fn enter_outbound_drag_capture_isolation() -> OutboundDragCaptureIsolationGuard {
    OUTBOUND_DRAG_CAPTURE_ISOLATION_DEPTH.with(|depth| {
        depth.set(depth.get().saturating_add(1));
    });
    OutboundDragCaptureIsolationGuard { _private: () }
}

/// 查询当前 UI 线程是否正处于原生外拖捕获隔离窗口内。
#[must_use]
pub fn is_outbound_drag_capture_isolated() -> bool {
    OUTBOUND_DRAG_CAPTURE_ISOLATION_DEPTH.with(|depth| depth.get() > 0)
}

/// 平台窗口：持有初始窗口配置与原生 Win32 事件循环。
pub struct PlatformWindow {
    #[cfg_attr(not(windows), allow(dead_code))]
    config: WindowConfig,
}

impl PlatformWindow {
    /// 创建原生平台窗口运行器（Windows 走 Win32，Linux 走原生 Wayland）。
    ///
    /// # Errors
    /// 在不支持的平台或系统初始化失败时返回 [`PlatformError`]。
    pub fn new(config: &WindowConfig) -> Result<Self, PlatformError> {
        #[cfg(windows)]
        {
            crate::win32_backend::enable_per_monitor_v2_dpi();
            Ok(Self {
                config: config.clone(),
            })
        }
        #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
        {
            Ok(Self {
                config: config.clone(),
            })
        }
        #[cfg(not(any(
            windows,
            all(unix, not(target_os = "macos"), not(target_os = "android"))
        )))]
        {
            let _ = config;
            Err(PlatformError::EventLoop(
                "native window backend is not implemented on this platform".to_string(),
            ))
        }
    }

    /// 运行原生平台事件循环直至主窗口关闭或应用退出。
    ///
    /// # Errors
    /// 当窗口创建或事件循环失败时返回 [`PlatformError`]。
    pub fn run<A: PlatformApp>(self, app: A) -> Result<(), PlatformError> {
        #[cfg(windows)]
        {
            crate::win32_backend::run_event_loop(self.config, app)
        }
        #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
        {
            let env_val = std::env::var("UNBOUND_LINUX_BACKEND").ok();
            let pref = crate::linux_backend::parse_linux_backend_env(env_val.as_deref())?;
            let display_env = crate::linux_backend::LinuxDisplayEnv::from_process();
            let candidates = crate::linux_backend::select_linux_backend_order(pref, &display_env)?;
            if candidates.len() == 1 {
                return match candidates[0] {
                    crate::linux_backend::LinuxBackendKind::Wayland => {
                        crate::wayland_backend::run_event_loop(self.config, app)
                    }
                    crate::linux_backend::LinuxBackendKind::X11 => {
                        crate::x11_backend::run_event_loop(self.config, app)
                    }
                };
            }
            // Auto 模式下先轻量探测 Wayland 连接可用性，失败再回退 X11，避免消耗 `app` 所有权。
            if crate::wayland_backend::can_connect_wayland() {
                crate::wayland_backend::run_event_loop(self.config, app)
            } else {
                crate::x11_backend::run_event_loop(self.config, app)
            }
        }
        #[cfg(not(any(
            windows,
            all(unix, not(target_os = "macos"), not(target_os = "android"))
        )))]
        {
            let _ = app;
            Err(PlatformError::EventLoop(
                "native window backend is not implemented on this platform".to_string(),
            ))
        }
    }
}

/// 获取窗口的原始句柄，供 `vkCreateWin32SurfaceKHR` 使用。
#[must_use]
pub fn raw_window_handle(window: &NativeWindow) -> Option<raw_window_handle::RawWindowHandle> {
    use raw_window_handle::HasWindowHandle;
    window.window_handle().ok().map(|handle| handle.as_raw())
}

/// 判定窗口配置是否允许向操作系统注册外部文件拖放接收。
///
/// 幽灵覆盖层（[`crate::floating::WindowRole::Ghost`]）绝不接收外部文件拖放；
/// 其余窗口按 [`WindowConfig::enable_file_drop`] 显式开关决定。
#[must_use]
pub const fn should_register_file_drop(config: &WindowConfig) -> bool {
    config.enable_file_drop && !matches!(config.role, crate::floating::WindowRole::Ghost)
}

/// 判定窗口配置是否应初始化并装配平台无障碍桥接。
///
/// 按 [`WindowConfig::enable_a11y`] 显式开关决定；关闭时窗口初始化与主循环均不创建无障碍子树。
#[must_use]
pub const fn should_enable_window_a11y(config: &WindowConfig) -> bool {
    config.enable_a11y
}

/// 判定窗口是否应将 OLE Drop 等重型宿主集成延迟至首帧呈现并显窗后挂载。
///
/// 显式开启 `defer_post_present_integrations` 或以隐藏态（`visible == false`，ADR-0070 零白屏延迟显窗）
/// 创建的窗口均走首帧后延迟挂载路径，将 OLE Drop 移出启动关键路径。
/// 注意：Win32 AccessKit UIA 子类化适配器不纳入延迟列表，详见 [`should_attach_win32_a11y_before_show`]。
#[must_use]
pub const fn should_defer_post_present_integrations(config: &WindowConfig) -> bool {
    config.defer_post_present_integrations || !config.visible
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn pump_a11y<A: PlatformApp>(
    app: &mut A,
    a11y: &mut PlatformA11y,
    state: &mut PlatformState,
    window: &NativeWindow,
) -> Flow {
    for request in a11y.drain_requests() {
        if app.accessibility_action(state, window, request) == Flow::Exit {
            return Flow::Exit;
        }
    }
    a11y.publish_with(|| app.accessibility_update_for_window(window));
    Flow::Continue
}

/// 向窗口事件队列推入新事件，并对同类的窗口几何变化（`Resized`、`Moved`）与鼠标移动（`CursorMoved`）
/// 执行原地合并。
///
/// 在 Win32 模态移动/缩放（`WM_ENTERSIZEMOVE`..`WM_EXITSIZEMOVE`）期间，操作系统会在单次
/// `DispatchMessageW` 调用内高频派发数百条 `WM_SIZE` 与 `WM_MOVE`。若逐条排队而不合并，消息循环在
/// 退出模态拖拽或单轮排空时会逐帧回放整条历史几何轨迹，在视觉上表现为极其缓慢的“滞后过渡动画”。
/// 原地覆盖未消费的旧几何事件可确保任意时刻队列中最多只保留最后一次真实窗口尺寸与位置。
///
/// 合并是对整条队列查找同类事件后原地覆盖，因此同类事件在批内最多保留最后一条，且其队列位置
/// 可能早于其间插入的其他事件；消费方不得依赖被合并事件的相对顺序。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn push_coalesced_event(events: &mut Vec<PlatformEvent>, event: PlatformEvent) {
    match event {
        PlatformEvent::Resized(extent) => {
            if let Some(existing) = events
                .iter_mut()
                .rev()
                .find(|ev| matches!(ev, PlatformEvent::Resized(_)))
            {
                *existing = PlatformEvent::Resized(extent);
            } else {
                events.push(PlatformEvent::Resized(extent));
            }
        }
        PlatformEvent::Moved { x, y } => {
            if let Some(PlatformEvent::Moved {
                x: prev_x,
                y: prev_y,
            }) = events
                .iter_mut()
                .rev()
                .find(|ev| matches!(ev, PlatformEvent::Moved { .. }))
            {
                *prev_x = x;
                *prev_y = y;
            } else {
                events.push(PlatformEvent::Moved { x, y });
            }
        }
        PlatformEvent::CursorMoved { x, y } => {
            if let Some(PlatformEvent::CursorMoved {
                x: prev_x,
                y: prev_y,
            }) = events.last_mut()
            {
                *prev_x = x;
                *prev_y = y;
            } else {
                events.push(PlatformEvent::CursorMoved { x, y });
            }
        }
        other => events.push(other),
    }
}

#[cfg(test)]
mod tests {
    use super::{PlatformWindow, should_enable_window_a11y, should_register_file_drop};
    use crate::floating::WindowRole;
    use crate::window::WindowConfig;

    #[test]
    fn should_register_file_drop_respects_explicit_flag_and_blocks_ghost_role() {
        let default_cfg = WindowConfig::default();
        assert!(should_register_file_drop(&default_cfg));

        let disabled_cfg = WindowConfig::default().with_file_drop(false);
        assert!(!should_register_file_drop(&disabled_cfg));

        let floating_enabled = WindowConfig::default().floating_island();
        assert!(should_register_file_drop(&floating_enabled));

        let floating_disabled = WindowConfig::default()
            .floating_island()
            .with_file_drop(false);
        assert!(!should_register_file_drop(&floating_disabled));

        let ghost_default = WindowConfig::default().ghost();
        assert!(!should_register_file_drop(&ghost_default));

        let ghost_explicit_true = WindowConfig {
            role: WindowRole::Ghost,
            enable_file_drop: true,
            ..WindowConfig::default()
        };
        assert!(!should_register_file_drop(&ghost_explicit_true));
    }

    #[test]
    fn should_enable_window_a11y_respects_explicit_flag_across_roles() {
        assert!(should_enable_window_a11y(&WindowConfig::default()));
        assert!(!should_enable_window_a11y(
            &WindowConfig::default().with_a11y(false)
        ));
        assert!(!should_enable_window_a11y(
            &WindowConfig::default().floating_island().with_a11y(false)
        ));
        assert!(!should_enable_window_a11y(
            &WindowConfig::default().ghost().with_a11y(false)
        ));
    }

    #[test]
    fn platform_window_preserves_decorations_file_drop_and_a11y_flags() {
        let decorated = WindowConfig {
            decorations: true,
            enable_file_drop: false,
            enable_a11y: false,
            ..WindowConfig::default()
        };
        let win_decorated =
            PlatformWindow::new(&decorated).expect("decorated config should build PlatformWindow");
        assert!(win_decorated.config.decorations);
        assert!(!win_decorated.config.enable_file_drop);
        assert!(!win_decorated.config.enable_a11y);

        let borderless = WindowConfig {
            decorations: false,
            enable_file_drop: true,
            enable_a11y: true,
            ..WindowConfig::default()
        };
        let win_borderless = PlatformWindow::new(&borderless)
            .expect("borderless config should build PlatformWindow");
        assert!(!win_borderless.config.decorations);
        assert!(win_borderless.config.enable_file_drop);
        assert!(win_borderless.config.enable_a11y);
    }
}
