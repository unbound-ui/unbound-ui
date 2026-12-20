//! 原生 Win32 平台后端。
//!
//! 后端直接基于官方 `windows` crate（0.62.2）的 Win32 API（`RegisterClassExW`、
//! `CreateWindowExW`、`PeekMessageW`、`MsgWaitForMultipleObjectsEx`）驱动事件循环与
//! 多窗口生命周期，不再依赖手写 FFI 块或 `winit`。
//! 引擎层通过 [`PlatformEvent`] 与 [`PlatformState`] 消费所有平台输入。

use std::sync::Arc;
use std::time::Instant;

use crate::a11y_platform::PlatformA11y;
use crate::native_window::NativeWindow;
#[cfg(windows)]
use crate::win32_window::Window;
use crate::window::{PlatformError, PlatformEvent, PlatformState, WindowConfig};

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

/// Win32 `WM_MOUSEMOVE` `wParam` 中的物理鼠标按键位掩码常量。
pub const MK_LBUTTON_MASK: usize = 0x0001;
pub const MK_RBUTTON_MASK: usize = 0x0002;
pub const MK_MBUTTON_MASK: usize = 0x0010;
pub const MK_XBUTTON1_MASK: usize = 0x0020;
pub const MK_XBUTTON2_MASK: usize = 0x0040;
pub const MK_TRACKED_BUTTONS_MASK: usize = MK_LBUTTON_MASK | MK_RBUTTON_MASK | MK_MBUTTON_MASK;

/// `WM_CANCELMODE` 触发时的捕获释放与事件派发计划。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CancelModePlan {
    pub release_capture: bool,
    pub emit_capture_lost: bool,
}

/// 纯逻辑判定收到 `WM_CANCELMODE` 时是否需要释放原生捕获并派发 `CaptureLost`。
#[must_use]
pub const fn resolve_cancel_mode_action(
    has_capture: bool,
    mouse_down_inside: bool,
    pressed_mouse_mask: usize,
) -> CancelModePlan {
    CancelModePlan {
        release_capture: has_capture,
        emit_capture_lost: has_capture || mouse_down_inside || pressed_mouse_mask != 0,
    }
}

/// `WM_MOUSEMOVE` 物理按键位掩码一致性自愈结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseMoveHealPlan {
    pub released_buttons: Vec<crate::window::MouseButton>,
    pub should_release_capture: bool,
    pub emit_capture_lost: bool,
    pub next_pressed_mask: usize,
    pub next_mouse_down_inside: bool,
}

/// 纯逻辑校验 `WM_MOUSEMOVE` 的 `wParam` 物理按键位掩码与窗口内部按下/捕获状态是否一致。
///
/// 当外部截图工具、UAC 或全局钩子吞掉 `WM_*BUTTONUP` 时，`WM_MOUSEMOVE` 的 `wParam`
/// 对应按键位已归零但窗口仍记录按下或持有 `SetCapture`；此时立即自愈释放捕获并补发
/// `CaptureLost` 与缺失的 `MouseInput { Released }`。
#[must_use]
pub fn resolve_mouse_move_heal(
    wparam_raw: usize,
    has_capture: bool,
    mouse_down_inside: bool,
    pressed_mouse_mask: usize,
) -> MouseMoveHealPlan {
    let tracked_mask = pressed_mouse_mask
        | if mouse_down_inside {
            MK_LBUTTON_MASK
        } else {
            0
        };
    let physical_tracked = wparam_raw & MK_TRACKED_BUTTONS_MASK;
    let physical_any = wparam_raw & (MK_TRACKED_BUTTONS_MASK | MK_XBUTTON1_MASK | MK_XBUTTON2_MASK);
    let stale_mask = tracked_mask & !physical_tracked;

    let mut released_buttons = Vec::new();
    if (stale_mask & MK_LBUTTON_MASK) != 0 {
        released_buttons.push(crate::window::MouseButton::Left);
    }
    if (stale_mask & MK_RBUTTON_MASK) != 0 {
        released_buttons.push(crate::window::MouseButton::Right);
    }
    if (stale_mask & MK_MBUTTON_MASK) != 0 {
        released_buttons.push(crate::window::MouseButton::Middle);
    }

    let should_release_capture = has_capture && physical_any == 0;
    let emit_capture_lost = should_release_capture || stale_mask != 0;
    let next_pressed_mask = tracked_mask & physical_tracked;
    let next_mouse_down_inside = (next_pressed_mask & MK_LBUTTON_MASK) != 0;

    MouseMoveHealPlan {
        released_buttons,
        should_release_capture,
        emit_capture_lost,
        next_pressed_mask,
        next_mouse_down_inside,
    }
}

/// 纯逻辑判定新建窗口首次显示时是否应使用无激活模式（Win32 `SW_SHOWNOACTIVATE`）。
///
/// 无论是浮窗还是实时拆出的临时 `Standard` 真窗，只要配置 `floating_policy.no_activate == true`，
/// 首次显示均不得抢占前景焦点，避免触发源窗口 `WM_CAPTURECHANGED` 中断拖拽捕获。
#[must_use]
pub const fn should_show_no_activate(config: &WindowConfig) -> bool {
    config.floating_policy.no_activate
}

/// 纯逻辑判定 `WM_MOUSEACTIVATE` 是否应永久返回 `MA_NOACTIVATE` 禁止点击激活。
///
/// 仅非标准角色（`Ghost` / `FloatingIsland`）在开启 `no_activate` 时永久拒绝鼠标激活；
/// 标准窗口（`WindowRole::Standard`）即便以无激活方式首次弹出（如 Tab 拆窗），
/// 后续松手激活或用户点击时仍应允许正常获得前台焦点。
#[must_use]
pub const fn should_suppress_mouse_activate(
    role: crate::floating::WindowRole,
    no_activate: bool,
) -> bool {
    !matches!(role, crate::floating::WindowRole::Standard) && no_activate
}

/// 纯逻辑判定是否应吞掉 `WM_SYSKEYUP` 防止 `Alt` 激活系统菜单并劫持焦点。
///
/// 匹配 `VK_MENU (0x12)`、`VK_LMENU (0xA4)` 与 `VK_RMENU (0xA5)`。
#[must_use]
pub const fn should_swallow_sys_key_up(vk: u16) -> bool {
    matches!(vk, 0x12 | 0xA4 | 0xA5)
}

/// 纯逻辑判定是否应吞掉 `WM_SYSCOMMAND`（拦截 `SC_KEYMENU = 0xF100`，放行 `SC_CLOSE` 等常规命令）。
#[must_use]
pub const fn should_swallow_sys_command(wparam_raw: usize) -> bool {
    ((wparam_raw & 0xFFF0) as u32) == 0xF100
}

/// 纯逻辑判定 `WM_SYSCOMMAND` 是否为 `Alt+Space` 触发的系统窗口菜单请求
/// （`SC_KEYMENU = 0xF100` 且 `lparam == VK_SPACE (0x20)`）。
#[must_use]
pub const fn is_alt_space_sys_command(wparam_raw: usize, lparam_raw: isize) -> bool {
    ((wparam_raw & 0xFFF0) as u32) == 0xF100 && lparam_raw == 0x20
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
            win32::enable_per_monitor_v2_dpi();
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
            win32::run_event_loop(self.config, app)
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

/// 判定窗口是否应将 OLE Drop 等重型宿主集成延迟至首帧呈现并显窗后挂载。
///
/// 显式开启 `defer_post_present_integrations` 或以隐藏态（`visible == false`，ADR-0070 零白屏延迟显窗）
/// 创建的窗口均走首帧后延迟挂载路径，将 OLE Drop 移出启动关键路径。
/// 注意：Win32 AccessKit UIA 子类化适配器不纳入延迟列表，详见 [`should_attach_win32_a11y_before_show`]。
#[must_use]
pub const fn should_defer_post_present_integrations(config: &WindowConfig) -> bool {
    config.defer_post_present_integrations || !config.visible
}

/// 判定 Win32 窗口是否必须在 `ShowWindow` 之前挂载轻量子类化 UIA 适配器。
///
/// `accesskit_windows::SubclassingAdapter` 依赖显窗前子类化以捕获 `WM_GETOBJECT`（显窗后
/// `IsWindowVisible` 为真会导致挂载永久失败），且惰性激活在辅助技术接入前几乎零开销，
/// 因此无论是否开启极速启动延迟挂载，均必须在显窗前完成挂载。
#[must_use]
pub const fn should_attach_win32_a11y_before_show(_config: &WindowConfig) -> bool {
    true
}

/// 首帧后延迟能力挂载状态机（纯状态抽象，便于跨平台 L1 单测覆盖）。
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeferredWindowIntegrations {
    accept_file_drops: bool,
    attached: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl DeferredWindowIntegrations {
    /// 根据窗口配置初始化延迟挂载状态。
    #[must_use]
    pub(crate) const fn new(accept_file_drops: bool, deferred: bool) -> Self {
        Self {
            accept_file_drops,
            attached: !deferred,
        }
    }

    /// 当窗口已完成首帧呈现并转为可见态时，触发一次性延迟挂载决策。
    ///
    /// 返回 `Some(should_attach_drop)` 表示本帧应立即挂载 A11y（以及按需挂载 OLE Drop），
    /// 后续再次调用返回 `None` 保证幂等。
    #[must_use]
    pub(crate) fn poll_attach_after_reveal(&mut self, window_visible: bool) -> Option<bool> {
        if self.attached || !window_visible {
            return None;
        }
        self.attached = true;
        Some(self.accept_file_drops)
    }

    /// 返回重型宿主集成是否已完成挂载。
    #[must_use]
    #[cfg(test)]
    pub(crate) const fn is_attached(&self) -> bool {
        self.attached
    }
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

/// Win32 窗口样式位常量（独立于目标平台暴露，便于跨平台单元测试验证样式选择策略）。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod style_bits {
    pub const WS_OVERLAPPED: u32 = 0x0000_0000;
    /// `WS_POPUP`：无边框方案曾使用的样式位。当前实现改用保留 `WS_CAPTION` 的
    /// `WS_OVERLAPPEDWINDOW`，本常量仅由样式单元测试断言"绝不出现 POPUP"时引用。
    #[allow(dead_code)]
    pub const WS_POPUP: u32 = 0x8000_0000;
    pub const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
    pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    pub const WS_CAPTION: u32 = 0x00C0_0000;
    pub const WS_SYSMENU: u32 = 0x0008_0000;
    pub const WS_THICKFRAME: u32 = 0x0004_0000;
    pub const WS_MINIMIZEBOX: u32 = 0x0002_0000;
    pub const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
    pub const WS_OVERLAPPEDWINDOW: u32 =
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
    #[cfg(test)]
    pub const CS_VREDRAW: u32 = 0x0001;
    #[cfg(test)]
    pub const CS_HREDRAW: u32 = 0x0002;
    #[cfg(test)]
    pub const CS_OWNDC: u32 = 0x0020;
    #[cfg(test)]
    pub const CS_CLASSDC: u32 = 0x0040;

    /// Win32 顶层任务栏应用窗口扩展样式位（`WS_EX_APPWINDOW`）。
    pub const WS_EX_APPWINDOW: u32 = 0x0004_0000;
    /// Win32 DirectComposition 无 GDI 重定向位图扩展样式位（`WS_EX_NOREDIRECTIONBITMAP`）。
    pub const WS_EX_NOREDIRECTIONBITMAP: u32 = 0x0020_0000;

    /// 判断当前建窗配置是否应附加 `WS_EX_NOREDIRECTIONBITMAP`。
    ///
    /// 仅在显式开启 `win32_no_redirection_bitmap` 且为普通顶层窗（非幽灵窗、非浮窗、
    /// 非纯穿透窗）时返回 `true`；Lavapipe 软光栅与回退路径绝不启用该标志。
    #[must_use]
    pub const fn should_use_no_redirection_bitmap(config: &crate::window::WindowConfig) -> bool {
        config.win32_no_redirection_bitmap
            && matches!(config.role, crate::floating::WindowRole::Standard)
            && !config.floating_policy.click_through
    }

    /// 计算 Win32 `CreateWindowExW` 的完整扩展样式位（`dwExStyle`）。
    #[must_use]
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn compute_window_ex_style(config: &crate::window::WindowConfig) -> u32 {
        use crate::floating::{WIN32_WS_EX_LAYERED, WIN32_WS_EX_TOPMOST, WIN32_WS_EX_TRANSPARENT};
        if config.role != crate::floating::WindowRole::Standard {
            return config.floating_policy.win32_ex_style_bits();
        }
        let mut bits = WS_EX_APPWINDOW;
        if config.floating_policy.always_on_top {
            bits |= WIN32_WS_EX_TOPMOST;
        }
        if config.floating_policy.click_through {
            bits |= WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT;
        }
        if should_use_no_redirection_bitmap(config) {
            bits |= WS_EX_NOREDIRECTIONBITMAP;
        }
        bits
    }

    /// Returns `true` when the window should use the dedicated Win32 ghost class without `CS_OWNDC`
    /// so `WS_EX_LAYERED` never conflicts with `CS_OWNDC` or `CS_CLASSDC`.
    #[must_use]
    pub const fn should_use_layered_ghost_class(
        role: crate::floating::WindowRole,
        policy: crate::floating::FloatingWindowPolicy,
    ) -> bool {
        matches!(role, crate::floating::WindowRole::Ghost) || policy.click_through
    }

    /// 计算 Win32 `WNDCLASSEXW::style` 位：
    /// - 标准窗（`UnboundUiWindowClass`）移除 `CS_HREDRAW | CS_VREDRAW`，避免缩放整窗无效化重绘；
    /// - 幽灵窗（`UnboundUiGhostClass`）保留原 `CS_HREDRAW | CS_VREDRAW`；
    /// - 两者均不设置 `CS_OWNDC`/`CS_CLASSDC`，确保运行时动态施加 `WS_EX_LAYERED` 有效。
    #[cfg(test)]
    #[must_use]
    pub const fn window_class_style_bits(use_ghost_class: bool) -> u32 {
        if use_ghost_class {
            CS_HREDRAW | CS_VREDRAW
        } else {
            0
        }
    }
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

/// 依据窗口配置选择原生窗口样式。
///
/// - `decorations = true`：标准系统装饰窗口（`WS_OVERLAPPEDWINDOW` 或不含 `WS_THICKFRAME`）。
/// - `decorations = false`：保留 `WS_OVERLAPPED | WS_CAPTION`（而非 `WS_POPUP`），确保 DWM
///   完整保留最小化/最大化/关闭系统过渡动画、阴影、Win11 圆角与 `HTTOP` 双击纵向全高显示；
///   同时在 `resizable = true` 时保留 `WS_THICKFRAME` 以支持四边/四角缩放与 Snap Layout，
///   非客户区标题栏与边框统一由 `WM_NCCALCSIZE` 返回 `0` 裁切，避免出现系统白边。
///
/// 判定指定窗口角色是否允许注册系统文件拖放（`DragAcceptFiles`）。
///
/// 幽灵覆盖层绝不接收外部文件拖放，避免透明层拦截底层窗口或桌面的拖放操作。
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn should_accept_file_drops(role: crate::floating::WindowRole) -> bool {
    !matches!(role, crate::floating::WindowRole::Ghost)
}

/// 计算隐藏创建的初始最大化窗口在首帧渲染前应预置的工作区几何与需保留的常规外框。
///
/// 当窗口因启动画面延迟显示（`visible = false`）且 `initial_maximized = true` 时：
/// - 优先保留 `config_normal_bounds`，缺省时回退到定位后的当前常规外框，供后续取消最大化还原；
/// - 将隐藏窗口预先尺寸化到目标显示器 `rcWork`，使首帧交换链与启动画面直接按最大化尺寸渲染。
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn resolve_deferred_maximized_bounds(
    config_normal_bounds: Option<crate::ScreenRect>,
    current_outer: Option<crate::ScreenRect>,
    work_area: (i32, i32, i32, i32),
) -> (Option<crate::ScreenRect>, crate::ScreenRect) {
    let preserved_normal = config_normal_bounds.or(current_outer);
    let work_w = (work_area.2 - work_area.0).max(1) as u32;
    let work_h = (work_area.3 - work_area.1).max(1) as u32;
    let maximized_work_rect = crate::ScreenRect::new(work_area.0, work_area.1, work_w, work_h);
    (preserved_normal, maximized_work_rect)
}

/// 当窗口处于鼠标穿透态时，返回 `WM_NCHITTEST` 应直接响应的 `HTTRANSPARENT (-1)`。
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn win32_nchittest_passthrough(click_through: bool) -> Option<isize> {
    if click_through { Some(-1) } else { None }
}

/// 无边框窗口对非客户区绘制/擦除/激活/标题图标消息的 Win32 分发决策。
///
/// 用于在保持 Windows 11 DWM 激活帧位（`WFACTIVEFRAME`）与标题/图标更新的同时，
/// 彻底阻止 `DefWindowProcW` 在 GDI 重定向表面绘制经典 Win7 标题栏与三按钮。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum BorderlessNcAction {
    /// 直接返回指定 `LRESULT`，不调用 `DefWindowProcW`
    /// （如 `WM_NCPAINT -> 0`、`WM_NCUAHDRAWCAPTION -> 0`、`WM_NCUAHDRAWFRAME -> 0`、`WM_ERASEBKGND -> 1`）。
    Return(isize),
    /// 临时摘除 `WS_CAPTION` 后透传给 `DefWindowProcW` 并立即恢复原样式
    /// （用于 `WM_NCACTIVATE`、`WM_SETTEXT`、`WM_SETICON`）。
    PassThroughWithoutCaption,
    /// 原样透传给 `DefWindowProcW`（带系统原生装饰窗口或其他消息）。
    PassThrough,
}

/// 根据消息类型与窗口装饰标志决定非客户区及标题/图标消息的处理策略。
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn resolve_borderless_nc_action(
    msg: u32,
    decorations: bool,
) -> BorderlessNcAction {
    if decorations {
        return BorderlessNcAction::PassThrough;
    }
    // Win32 常量：
    // WM_SETTEXT = 0x000C, WM_ERASEBKGND = 0x0014, WM_SETICON = 0x0080,
    // WM_NCPAINT = 0x0085, WM_NCACTIVATE = 0x0086,
    // WM_NCUAHDRAWCAPTION = 0x00AE, WM_NCUAHDRAWFRAME = 0x00AF。
    match msg {
        0x0085 | 0x00AE | 0x00AF => BorderlessNcAction::Return(0),
        0x0014 => BorderlessNcAction::Return(1),
        0x000C | 0x0080 | 0x0086 => BorderlessNcAction::PassThroughWithoutCaption,
        _ => BorderlessNcAction::PassThrough,
    }
}

/// Win32 `WM_PAINT`（`0x000F`）消息的处理决策。
///
/// 在透明 Vulkan 交换链（`clear_alpha = 0.0`）叠加 DWM Mica 材质场景下，绝不可将 `WM_PAINT`
/// 透传给 `DefWindowProcW`（后者内部调用 `BeginPaint`/`EndPaint` 触碰 `CS_OWNDC` GDI 重定向表面，
/// 存在透出纯白矩形的潜伏风险）；必须统一通过 `ValidateRect(hwnd, None)` 清除脏区并返回 `LRESULT(0)`。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Win32PaintAction {
    /// 仅调用 `ValidateRect(hwnd, None)` 并返回 `LRESULT(0)`（窗口最小化或已销毁时跳过重绘请求）。
    ValidateOnly,
    /// 调用 `ValidateRect(hwnd, None)` 并标记 `redraw_requested = true` 以防遮挡恢复后丢帧，返回 `LRESULT(0)`。
    ValidateAndRequestRedraw,
}

/// 决策 Win32 `WM_PAINT` 消息的响应策略（永不透传 `DefWindowProcW`）。
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn resolve_win32_paint_action(
    is_iconic: bool,
    is_destroyed: bool,
) -> Win32PaintAction {
    if is_iconic || is_destroyed {
        Win32PaintAction::ValidateOnly
    } else {
        Win32PaintAction::ValidateAndRequestRedraw
    }
}

/// 判定系统消息是否应触发桌面壁纸/纯色背景刷新事件（`PlatformEvent::WallpaperChanged`）。
///
/// 覆盖两类系统广播：
/// - `WM_SYSCOLORCHANGE`（`0x0015`）：系统纯色桌面背景或调色板变更时广播；
/// - `WM_SETTINGCHANGE`（`0x001A`）：`wparam == SPI_SETDESKWALLPAPER (0x0014)`，或 `lparam`
///   区域名为 `"Wallpaper"` / `"Colors"`（忽略大小写）。
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn should_emit_wallpaper_changed_for_message(
    msg: u32,
    wparam: usize,
    setting_area: Option<&str>,
) -> bool {
    const WM_SYSCOLORCHANGE_ID: u32 = 0x0015;
    const WM_SETTINGCHANGE_ID: u32 = 0x001A;
    const SPI_SETDESKWALLPAPER_ID: usize = 0x0014;

    match msg {
        WM_SYSCOLORCHANGE_ID => true,
        WM_SETTINGCHANGE_ID => {
            wparam == SPI_SETDESKWALLPAPER_ID
                || setting_area.is_some_and(|s| {
                    s.eq_ignore_ascii_case("Wallpaper") || s.eq_ignore_ascii_case("Colors")
                })
        }
        _ => false,
    }
}

/// 判定系统消息是否涉及操作系统区域或日期时间格式变更。
///
/// 当收到 `WM_SETTINGCHANGE`（`0x001A`）且 `lparam` 区域名为 `"intl"`（忽略 ASCII 大小写）时返回 `true`。
#[must_use]
pub fn should_check_locale_format_for_message(msg: u32, setting_area: Option<&str>) -> bool {
    const WM_SETTINGCHANGE_ID: u32 = 0x001A;
    msg == WM_SETTINGCHANGE_ID && setting_area.is_some_and(|s| s.eq_ignore_ascii_case("intl"))
}

/// 比较最新系统日期时间格式快照与缓存快照，仅在实际发生变化时更新缓存并返回 `true`。
///
/// 用于 `WM_SETTINGCHANGE("intl")` 去重防抖，避免 Windows 连续广播多次 `"intl"` 时触发冗余刷新。
#[must_use]
pub fn update_cached_date_time_format(
    cached: &mut Option<crate::system_date_time::PlatformDateTimeFormat>,
    current: crate::system_date_time::PlatformDateTimeFormat,
) -> bool {
    if cached.as_ref() == Some(&current) {
        return false;
    }
    *cached = Some(current);
    true
}

/// Win32 `WM_WTSSESSION_CHANGE` 会话通知常量：`WTS_CONSOLE_DISCONNECT`。
pub const WIN32_WTS_CONSOLE_DISCONNECT: usize = 0x2;
/// Win32 `WM_WTSSESSION_CHANGE` 会话通知常量：`WTS_REMOTE_DISCONNECT`。
pub const WIN32_WTS_REMOTE_DISCONNECT: usize = 0x4;
/// Win32 `WM_WTSSESSION_CHANGE` 会话通知常量：`WTS_SESSION_LOGOFF`。
pub const WIN32_WTS_SESSION_LOGOFF: usize = 0x6;
/// Win32 `WM_WTSSESSION_CHANGE` 会话通知常量：`WTS_SESSION_LOCK`。
pub const WIN32_WTS_SESSION_LOCK: usize = 0x7;
/// Win32 `WM_WTSSESSION_CHANGE` 会话通知常量：`WTS_SESSION_UNLOCK`。
pub const WIN32_WTS_SESSION_UNLOCK: usize = 0x8;

/// Win32 `WM_POWERBROADCAST` 电源事件常量：`PBT_APMSUSPEND`。
pub const WIN32_PBT_APMSUSPEND: usize = 0x0004;
/// Win32 `WM_POWERBROADCAST` 电源事件常量：`PBT_APMRESUMECRITICAL`。
pub const WIN32_PBT_APMRESUMECRITICAL: usize = 0x0006;
/// Win32 `WM_POWERBROADCAST` 电源事件常量：`PBT_APMRESUMESUSPEND`。
pub const WIN32_PBT_APMRESUMESUSPEND: usize = 0x0007;
/// Win32 `WM_POWERBROADCAST` 电源事件常量：`PBT_APMRESUMEAUTOMATIC`。
pub const WIN32_PBT_APMRESUMEAUTOMATIC: usize = 0x0012;

/// Win32 `WM_SIZE` 尺寸类型常量：`SIZE_RESTORED`。
pub const WIN32_SIZE_RESTORED: u32 = 0;
/// Win32 `WM_SIZE` 尺寸类型常量：`SIZE_MINIMIZED`。
pub const WIN32_SIZE_MINIMIZED: u32 = 1;
/// Win32 `WM_SIZE` 尺寸类型常量：`SIZE_MAXIMIZED`。
pub const WIN32_SIZE_MAXIMIZED: u32 = 2;

/// Win32 非客户区最小化按钮（`HTMINBUTTON`）释放后的处置动作。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Win32NcMinButtonAction {
    /// 透传给 `DefWindowProcW`（系统原生装饰窗口）。
    PassThrough,
    /// 直接调用 `ShowWindow(SW_MINIMIZE)`（未启用内容护盾的普通无边框窗口，保持零回归）。
    DirectMinimize,
    /// 收口至受控最小化事件路径，推入 `PlatformEvent::MinimizeRequested` 供上层净帧后最小化。
    EmitMinimizeRequested,
}

/// 判定 Win32 `WM_NCLBUTTONUP(HTMINBUTTON)` 的路由策略。
#[must_use]
pub const fn resolve_win32_nc_min_button_action(
    decorations: bool,
    policy: crate::content_shield::WindowContentShieldPolicy,
) -> Win32NcMinButtonAction {
    if decorations {
        return Win32NcMinButtonAction::PassThrough;
    }
    if policy.should_intercept_nc_minimize() {
        Win32NcMinButtonAction::EmitMinimizeRequested
    } else {
        Win32NcMinButtonAction::DirectMinimize
    }
}

/// 将 Win32 `WM_WTSSESSION_CHANGE` 的 `wParam` 分类为统一的 [`crate::window::SystemSessionEvent`]。
///
/// 零 OS 依赖纯 Rust 分类器；未关心的会话通知（如连接/登录/远控变更）返回 `None`。
#[must_use]
pub const fn classify_wts_session_change(
    wparam: usize,
) -> Option<crate::window::SystemSessionEvent> {
    use crate::window::SystemSessionEvent;
    match wparam {
        WIN32_WTS_SESSION_LOCK => Some(SystemSessionEvent::SessionLocked),
        WIN32_WTS_SESSION_UNLOCK => Some(SystemSessionEvent::SessionUnlocked),
        WIN32_WTS_CONSOLE_DISCONNECT | WIN32_WTS_REMOTE_DISCONNECT | WIN32_WTS_SESSION_LOGOFF => {
            Some(SystemSessionEvent::SessionSwitched)
        }
        _ => None,
    }
}

/// 将 Win32 `WM_POWERBROADCAST` 的 `wParam` 分类为统一的 [`crate::window::SystemSessionEvent`]。
///
/// 零 OS 依赖纯 Rust 分类器；电源状态变化（如交直流切换、显示器亮灭设置变更）返回 `None`。
#[must_use]
pub const fn classify_power_broadcast(wparam: usize) -> Option<crate::window::SystemSessionEvent> {
    use crate::window::SystemSessionEvent;
    match wparam {
        WIN32_PBT_APMSUSPEND => Some(SystemSessionEvent::PowerSuspending),
        WIN32_PBT_APMRESUMECRITICAL | WIN32_PBT_APMRESUMESUSPEND | WIN32_PBT_APMRESUMEAUTOMATIC => {
            Some(SystemSessionEvent::PowerResumed)
        }
        _ => None,
    }
}

/// 处理单条 Win32 `WM_SIZE` 消息后的状态迁移结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Win32SizeTransition {
    /// 窗口新进入最小化态，已向事件队列无损推入 `PlatformEvent::Minimized(true)`。
    EnteredMinimized,
    /// 重复的最小化消息，未产生新事件。
    NoOp,
    /// 非最小化尺寸更新；携带是否刚从最小化恢复及是否推入了非零 `Resized` 事件。
    Updated {
        /// 本次 `WM_SIZE` 到达前是否处于最小化态。
        was_minimized: bool,
        /// 本次是否从最小化态恢复（已推入 `PlatformEvent::Minimized(false)`）。
        exited_minimized: bool,
        /// 本次是否推入/合并了非零尺寸的 `PlatformEvent::Resized`。
        resized: bool,
    },
}

/// 将 Win32 `WM_SIZE` 状态迁移写入合并事件队列，保证 `SIZE_MINIMIZED` 在高频尺寸消息合并下无损透传。
#[must_use]
pub fn enqueue_win32_size_event(
    events: &mut Vec<PlatformEvent>,
    minimized: &mut bool,
    size_type: u32,
    width: u32,
    height: u32,
    is_iconic: bool,
) -> Win32SizeTransition {
    if size_type == WIN32_SIZE_MINIMIZED {
        if !std::mem::replace(minimized, true) {
            push_coalesced_event(events, PlatformEvent::Minimized(true));
            return Win32SizeTransition::EnteredMinimized;
        }
        return Win32SizeTransition::NoOp;
    }
    let was_minimized = *minimized;
    let exited_minimized = (size_type == WIN32_SIZE_RESTORED || size_type == WIN32_SIZE_MAXIMIZED)
        && std::mem::replace(minimized, false);
    if exited_minimized {
        push_coalesced_event(events, PlatformEvent::Minimized(false));
    }
    let resized = if !is_iconic && width > 0 && height > 0 {
        push_coalesced_event(
            events,
            PlatformEvent::Resized(crate::resize::Extent::new(width, height)),
        );
        true
    } else {
        false
    };
    Win32SizeTransition::Updated {
        was_minimized,
        exited_minimized,
        resized,
    }
}

/// 判定非模态 `WM_SIZE` / `WM_DPICHANGED` 是否需要投递 `WM_APP_WAKE` 唤醒主循环。
///
/// 外部进程通过 `MoveWindow` / `SetWindowPos` / 系统贴靠跨进程发送的 `WM_SIZE` 与 `WM_DPICHANGED`
/// 属于同步发送消息（sent message），在主循环处于 `MsgWaitForMultipleObjectsEx` 空闲休眠时会被内核直接派发给
/// `wnd_proc` 而不一定打断等待；非模态下显式投递 `WM_APP_WAKE` 可确保主循环立即苏醒并重建交换链出帧。
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn should_post_wake_on_size_change(
    width: u32,
    height: u32,
    in_modal_loop: bool,
) -> bool {
    width > 0 && height > 0 && !in_modal_loop
}

/// 无边框窗口对 `WM_NCCALCSIZE` 的处理决策（复用共享 [`crate::resize::NcCalcSizeAction`]）。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) type BorderlessNcCalcSizeAction = crate::resize::NcCalcSizeAction;

/// 判定无边框窗口对 `WM_NCCALCSIZE` 的处理策略。
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const fn resolve_borderless_nccalcsize_action(
    decorations: bool,
    is_iconic: bool,
    is_fullscreen: bool,
    is_zoomed: bool,
    wparam_non_zero: bool,
    anchor: crate::resize::ResizeAnchor,
) -> BorderlessNcCalcSizeAction {
    crate::resize::resolve_nccalcsize_action(
        decorations,
        is_iconic,
        is_fullscreen,
        is_zoomed,
        wparam_non_zero,
        anchor,
    )
}

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn compute_window_style(config: &WindowConfig) -> u32 {
    use style_bits::*;
    if config.role == crate::floating::WindowRole::Ghost {
        return WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN;
    }
    // 标准窗口（含无边框模式）统一保留 WS_SYSMENU 与完整重叠窗口样式位，
    // 并默认启用 WS_CLIPCHILDREN 避免嵌入式子窗口附着前后的样式窗口期不一致，
    // 确保 Win11 DWM 维持圆角、阴影、系统过渡动画、系统菜单与 Snap Layouts；
    // 无边框模式的非客户区由 WM_NCCALCSIZE(wparam != 0) 裁切归零。
    if config.resizable {
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN
    } else {
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN
    }
}

/// 将相对等待时长转换为 Win32 `SetWaitableTimer` 所需的负值 100 纳秒间隔。
///
/// 零时长返回 `0`；非零时长至少为 `-1`（100 ns），极大值钳制在 `-i64::MAX` 以防溢出。
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn duration_to_win32_relative_due_time(wait: std::time::Duration) -> i64 {
    if wait.is_zero() {
        return 0;
    }
    let ticks_100ns = (wait.as_nanos() / 100).clamp(1, i64::MAX as u128);
    -(ticks_100ns as i64)
}

#[cfg(windows)]
mod win32 {
    use super::*;
    use core::ffi::c_void;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU32, Ordering};
    use std::time::Duration;

    use ::windows::Win32::Foundation::{
        COLORREF, CloseHandle, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
    };
    use ::windows::Win32::Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
        MonitorFromWindow, ScreenToClient, ValidateRect,
    };
    use ::windows::Win32::System::DataExchange::{
        AddClipboardFormatListener, GetClipboardSequenceNumber, RemoveClipboardFormatListener,
    };
    use ::windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use ::windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
    use ::windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
    };
    use ::windows::Win32::System::RemoteDesktop::{
        NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
    };
    use ::windows::Win32::UI::Controls::WM_MOUSELEAVE;
    use ::windows::Win32::UI::HiDpi::{
        AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem,
        SetProcessDpiAwarenessContext,
    };
    use ::windows::Win32::UI::Input::Ime::{
        GCS_COMPSTR, GCS_CURSORPOS, GCS_RESULTSTR, HIMC, IME_COMPOSITION_STRING, IMECHARPOSITION,
        IMR_QUERYCHARPOSITION, ImmGetCompositionStringW, ImmGetContext, ImmGetDescriptionW,
        ImmReleaseContext,
    };
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{
        GetCapture, GetFocus, GetKeyState, GetKeyboardLayout, GetKeyboardState, MAPVK_VSC_TO_VK,
        MapVirtualKeyW, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
        ToUnicode, TrackMouseEvent, VK_APPS, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DELETE, VK_DOWN,
        VK_END, VK_ESCAPE, VK_F1, VK_F24, VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT,
        VK_PRIOR, VK_PROCESSKEY, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
    };
    use ::windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, DragQueryPoint, HDROP};
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW,
        DestroyWindow, DispatchMessageW, GWL_EXSTYLE, GWL_STYLE, GWLP_USERDATA, GetClientRect,
        GetCursorPos, GetWindowLongPtrW, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
        HTCLIENT, HTCLOSE, HTLEFT, HTMAXBUTTON, HTMINBUTTON, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
        HTTRANSPARENT, HWND_TOPMOST, IDC_ARROW, IsChild, IsIconic, IsZoomed, LWA_ALPHA,
        LoadCursorW, MA_NOACTIVATE, MINMAXINFO, MSG, MWMO_INPUTAVAILABLE,
        MsgWaitForMultipleObjectsEx, NCCALCSIZE_PARAMS, PM_REMOVE, PeekMessageW, PostMessageW,
        QS_ALLINPUT, RegisterClassExW, SC_KEYMENU, SIZE_MINIMIZED, SW_MAXIMIZE, SW_MINIMIZE,
        SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
        SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage,
        WA_INACTIVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE, WM_CANCELMODE, WM_CAPTURECHANGED,
        WM_CHAR, WM_CLIPBOARDUPDATE, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
        WM_DROPFILES, WM_ENTERMENULOOP, WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_EXITMENULOOP,
        WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION,
        WM_IME_NOTIFY, WM_IME_REQUEST, WM_IME_SETCONTEXT, WM_IME_STARTCOMPOSITION, WM_KEYDOWN,
        WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
        WM_MOUSEACTIVATE, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_MOVE, WM_NCACTIVATE,
        WM_NCCALCSIZE, WM_NCCREATE, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP,
        WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_NCPAINT, WM_PAINT, WM_POWERBROADCAST, WM_QUIT,
        WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFOCUS, WM_SETICON, WM_SETTEXT,
        WM_SETTINGCHANGE, WM_SHOWWINDOW, WM_SIZE, WM_SIZING, WM_SYSCHAR, WM_SYSCOLORCHANGE,
        WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_THEMECHANGED, WM_WINDOWPOSCHANGED,
        WM_WTSSESSION_CHANGE, WM_XBUTTONDOWN, WM_XBUTTONUP, WNDCLASSEXW, WS_EX_LAYERED, WS_SYSMENU,
    };
    use ::windows::core::{BOOL, PCWSTR, s, w};

    use crate::heartbeat::{MainLoopHeartbeat, MainLoopPhase};
    use crate::pacing::PresentWaitPolicy;
    use crate::resize::Extent;
    use crate::win32_window::{CursorIcon, WM_APP_WAKE};
    use crate::window::{
        ButtonState, ImeEvent, Modifiers, MouseButton, PlatformEvent, PlatformKey, WindowPosition,
        apply, resolve_window_placement,
    };

    const INFINITE_TIMEOUT: u32 = u32::MAX;
    /// 未公开的 Aero/Classic 非客户区标题栏绘制消息。
    const WM_NCUAHDRAWCAPTION: u32 = 0x00AE;
    /// 未公开的 Aero/Classic 非客户区边框绘制消息。
    const WM_NCUAHDRAWFRAME: u32 = 0x00AF;
    /// DWM 强调色/着色变化广播消息（`WM_DWMCOLORIZATIONCOLORCHANGED`）。
    const WM_DWMCOLORIZATIONCOLORCHANGED: u32 = 0x0320;

    /// `CreateWaitableTimerExW` 高分辨率定时器标志（Windows 10 1803+）。
    const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 0x0000_0002;
    /// `TIMER_ALL_ACCESS`（`STANDARD_RIGHTS_REQUIRED | SYNCHRONIZE | 0x3`）。
    const TIMER_ALL_ACCESS: u32 = 0x001F_0003;
    /// 高分辨率定时器免系统调用自旋阈值：短于该时长直接返回循环由 pacer 精确自旋。
    const HIGH_RES_MIN_WAIT: Duration = Duration::from_micros(250);

    type CreateWaitableTimerExWFn =
        unsafe extern "system" fn(*const c_void, PCWSTR, u32, u32) -> HANDLE;
    type SetWaitableTimerFn = unsafe extern "system" fn(
        HANDLE,
        *const i64,
        i32,
        *const c_void,
        *const c_void,
        BOOL,
    ) -> BOOL;

    /// Win32 高分辨率可等待定时器封装（ADR-0030）。
    ///
    /// 通过从 `kernel32.dll` 动态解析 `CreateWaitableTimerExW` 与 `SetWaitableTimer`，
    /// 创建带 `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION` 的自动复位定时器，仅作用于本进程等待句柄，
    /// 避免调用 `timeBeginPeriod(1)` 影响全局系统时钟与功耗；在不支持的系统上返回 `None` 并优雅回退。
    struct HighResWaitableTimer {
        handle: HANDLE,
        set_waitable_timer: SetWaitableTimerFn,
    }

    impl HighResWaitableTimer {
        fn try_create() -> Option<Self> {
            // SAFETY: `kernel32.dll` 常驻所有 Win32 进程；若符号不存在或系统不支持
            // `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`，返回空句柄并回退原有等待逻辑。
            unsafe {
                let module = GetModuleHandleW(w!("kernel32.dll")).ok()?;
                let create_proc = GetProcAddress(module, s!("CreateWaitableTimerExW"))?;
                let set_proc = GetProcAddress(module, s!("SetWaitableTimer"))?;
                let create_waitable_timer_ex: CreateWaitableTimerExWFn =
                    core::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        CreateWaitableTimerExWFn,
                    >(create_proc);
                let set_waitable_timer: SetWaitableTimerFn = core::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    SetWaitableTimerFn,
                >(set_proc);
                let handle = create_waitable_timer_ex(
                    core::ptr::null(),
                    PCWSTR::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                );
                if handle.0.is_null() || handle.0 == (-1isize as *mut c_void) {
                    return None;
                }
                Some(Self {
                    handle,
                    set_waitable_timer,
                })
            }
        }

        /// 以相对等待时长装填一次性高分辨率定时器；装填失败时返回 `false` 以便调用方回退。
        fn arm(&self, wait: Duration) -> bool {
            let due_time = duration_to_win32_relative_due_time(wait);
            if due_time == 0 {
                return false;
            }
            // SAFETY: `self.handle` 为本结构体持有的有效定时器句柄，`due_time` 位于当前栈帧。
            unsafe {
                (self.set_waitable_timer)(
                    self.handle,
                    &raw const due_time,
                    0,
                    core::ptr::null(),
                    core::ptr::null(),
                    BOOL(0),
                )
                .as_bool()
            }
        }

        fn handle(&self) -> HANDLE {
            self.handle
        }
    }

    impl Drop for HighResWaitableTimer {
        fn drop(&mut self) {
            if !self.handle.0.is_null() && self.handle.0 != (-1isize as *mut c_void) {
                // SAFETY: 释放由 `CreateWaitableTimerExW` 创建的定时器句柄，仅在 Drop 时调用一次。
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
            }
        }
    }

    /// 等待下一批 Win32 消息或帧截止时间到期。
    ///
    /// - `wait = None`：无限期阻塞直至新消息到达（不挂载定时器句柄，防止旧定时器误唤醒空闲态）；
    /// - `wait = Some(dur)`：优先通过高分辨率可等待定时器唤醒，创建或装填失败时优雅回退至
    ///   `MsgWaitForMultipleObjectsEx` 毫秒超时等待。
    fn wait_for_events_or_deadline(
        high_res_timer: Option<&HighResWaitableTimer>,
        wait: Option<Duration>,
    ) {
        let Some(wait) = wait else {
            unsafe {
                let _ = MsgWaitForMultipleObjectsEx(
                    None,
                    INFINITE_TIMEOUT,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                );
            }
            return;
        };

        if let Some(timer) = high_res_timer {
            if wait <= HIGH_RES_MIN_WAIT {
                return;
            }
            if timer.arm(wait) {
                let handles = [timer.handle()];
                unsafe {
                    let _ = MsgWaitForMultipleObjectsEx(
                        Some(handles.as_slice()),
                        INFINITE_TIMEOUT,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    );
                }
                return;
            }
        }

        if wait <= Duration::from_millis(1) {
            return;
        }
        let timeout_ms = wait.as_millis().min(u128::from(INFINITE_TIMEOUT - 1)) as u32;
        unsafe {
            let _ = MsgWaitForMultipleObjectsEx(None, timeout_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }

    /// 模态缩放即时帧的最小间隔：固定为 `Duration::ZERO`，仅保留作禁止模态缩放跳帧的契约守卫，
    /// 实际防重入由 `MODAL_FRAME_BUSY` 承担，确保高频连续 `WM_SIZE` 不跳过最新尺寸帧。
    #[cfg(test)]
    pub(crate) const MODAL_FRAME_MIN_INTERVAL: std::time::Duration = std::time::Duration::ZERO;

    std::thread_local! {
        /// 在 `DispatchMessageW` 进入系统模态缩放循环期间挂载的单步即时渲染回调。
        static MODAL_FRAME_CALLBACK: std::cell::Cell<Option<*mut dyn FnMut(HWND)>> = const { std::cell::Cell::new(None) };
        /// 防止模态缩放即时渲染期间产生递归重入的守卫标志。
        static MODAL_FRAME_BUSY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// 在单次 `DispatchMessageW` 派发期间临时挂载模态即时帧回调，离开作用域即卸载。
    struct ModalDispatchGuard;

    impl ModalDispatchGuard {
        fn install<'a>(cb: &'a mut dyn FnMut(HWND)) -> Self {
            // SAFETY: 裸指针仅在当前栈帧 `ModalDispatchGuard` 存活期内有效，`Drop` 时无条件清空。
            let raw: *mut dyn FnMut(HWND) = unsafe {
                core::mem::transmute::<&'a mut dyn FnMut(HWND), *mut (dyn FnMut(HWND) + 'static)>(
                    cb,
                )
            };
            MODAL_FRAME_CALLBACK.with(|slot| slot.set(Some(raw)));
            Self
        }
    }

    impl Drop for ModalDispatchGuard {
        fn drop(&mut self) {
            MODAL_FRAME_CALLBACK.with(|slot| slot.set(None));
        }
    }

    /// 模态缩放即时帧入口：请求并同步渲染一帧，避免尺寸变化积压到拖拽结束才消费；
    /// 仅保留 `MODAL_FRAME_BUSY` 防重入守卫，不设帧间隔节流以杜绝跳过最新 `WM_SIZE` 帧。
    fn trigger_modal_immediate_frame(hwnd: HWND) {
        let busy = MODAL_FRAME_BUSY.with(|flag| {
            if flag.get() {
                true
            } else {
                flag.set(true);
                false
            }
        });
        if busy {
            return;
        }
        struct ModalBusyResetGuard;
        impl Drop for ModalBusyResetGuard {
            fn drop(&mut self) {
                MODAL_FRAME_BUSY.with(|flag| flag.set(false));
            }
        }
        let _busy_guard = ModalBusyResetGuard;

        let cb_ptr = MODAL_FRAME_CALLBACK.with(std::cell::Cell::get);
        if let Some(ptr) = cb_ptr {
            // SAFETY: `ptr` 由当前线程上层的 `ModalDispatchGuard` 挂载，且 `MODAL_FRAME_BUSY` 已阻止重入。
            unsafe {
                (*ptr)(hwnd);
            }
        }
    }

    pub(super) fn enable_per_monitor_v2_dpi() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }

    // 壁纸与系统纯色变更消息的判定统一复用跨平台纯逻辑 `should_emit_wallpaper_changed_for_message`。

    fn is_system_dark_mode() -> bool {
        let mut data: u32 = 1;
        let mut size = core::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut data).cast::<c_void>()),
                Some(&raw mut size),
            )
        };
        status.is_ok() && data == 0
    }

    /// 查询系统当前是否开启高对比度模式（读 `HKCU\Control Panel\Accessibility\HighContrast\Flags` 十进制 `REG_SZ` 的 `HCF_HIGHCONTRASTON` 位 `0x1`）。
    fn is_system_high_contrast() -> bool {
        let mut buf = [0u16; 32];
        let mut size = core::mem::size_of_val(&buf) as u32;
        // SAFETY: `buf` 已初始化为 32 个 `u16`（64 字节），`size` 与缓冲区字节长度严格一致。
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Control Panel\\Accessibility\\HighContrast"),
                w!("Flags"),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast::<c_void>()),
                Some(&raw mut size),
            )
        };
        if status.is_err() || size < 2 {
            return false;
        }
        let units = (size as usize / 2).min(buf.len());
        let trimmed = &buf[..units];
        let len = trimmed
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(trimmed.len());
        String::from_utf16(&trimmed[..len])
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .is_some_and(|flags| (flags & 0x1) != 0)
    }

    /// 零 I/O 检测窗口所在显示器句柄是否变化，变化时推入 `PlatformEvent::MonitorChanged`。
    fn check_and_emit_monitor_change(hwnd: HWND, data: &WindowUserData) {
        use ::windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
        // SAFETY: `hwnd` 为当前消息所属有效窗口句柄，`MonitorFromWindow` 仅做纯句柄查询，无 I/O。
        let monitor_id = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }.0 as isize;
        if monitor_id == 0 {
            return;
        }
        let prev = data.last_monitor.get();
        if prev == 0 {
            data.last_monitor.set(monitor_id);
        } else if prev != monitor_id {
            data.last_monitor.set(monitor_id);
            data.events
                .borrow_mut()
                .push(PlatformEvent::MonitorChanged { monitor_id });
            data.redraw_requested.store(true, Ordering::Release);
        }
    }

    /// 安全解码 `WM_SETTINGCHANGE` 的 `lparam` 宽字符串参数（限制最大长度防止越界扫描）。
    fn read_setting_change_area(lparam: LPARAM) -> Option<String> {
        if lparam.0 == 0 {
            return None;
        }
        let ptr = lparam.0 as *const u16;
        let mut len = 0usize;
        const MAX_LEN: usize = 128;
        // SAFETY: `WM_SETTINGCHANGE` 非零 `lparam` 由系统保证指向 NUL 结尾的 UTF-16 字符串。
        while len < MAX_LEN {
            let ch = unsafe { *ptr.add(len) };
            if ch == 0 {
                break;
            }
            len += 1;
        }
        let slice = unsafe { core::slice::from_raw_parts(ptr, len) };
        Some(String::from_utf16_lossy(slice))
    }

    /// 使用与当前线程消息队列同步的 `GetKeyState` 读取修饰键状态（严禁使用竞态的 `GetAsyncKeyState`）。
    fn current_modifiers() -> Modifiers {
        unsafe {
            Modifiers {
                shift: (GetKeyState(i32::from(VK_SHIFT.0)) as u16 & 0x8000) != 0,
                control: (GetKeyState(i32::from(VK_CONTROL.0)) as u16 & 0x8000) != 0,
                alt: (GetKeyState(i32::from(VK_MENU.0)) as u16 & 0x8000) != 0,
                meta: ((GetKeyState(i32::from(VK_LWIN.0)) as u16 & 0x8000) != 0)
                    || ((GetKeyState(i32::from(VK_RWIN.0)) as u16 & 0x8000) != 0),
            }
        }
    }

    /// 刷新窗口缓存的修饰键并在变化时先于当前消息压入 `PlatformEvent::ModifiersChanged`。
    fn refresh_modifiers(data: &WindowUserData) {
        let mut cached = data.last_modifiers.get();
        if let Some(event) = super::sync_modifiers_if_changed(&mut cached, current_modifiers()) {
            data.last_modifiers.set(cached);
            data.events.borrow_mut().push(event);
        }
    }

    pub(super) fn translate_vk(vk: u16, scan_code: u32, recover_process_key: bool) -> PlatformKey {
        // 非 IME 输入态或抬起事件收到 VK_PROCESSKEY 时，按物理扫描码还原真实虚拟键，
        // 避免中文输入法下字母热键（如 Z 键）退化为 Other(0xE5) -> '\0'。
        let vk = if vk == VK_PROCESSKEY.0 && recover_process_key && scan_code != 0 {
            let mapped = unsafe { MapVirtualKeyW(scan_code, MAPVK_VSC_TO_VK) };
            if mapped != 0 && mapped != u32::from(VK_PROCESSKEY.0) {
                mapped as u16
            } else {
                vk
            }
        } else {
            vk
        };
        match vk {
            x if x == VK_RETURN.0 => PlatformKey::Named("Enter".into()),
            x if x == VK_ESCAPE.0 => PlatformKey::Named("Escape".into()),
            x if x == VK_TAB.0 => PlatformKey::Named("Tab".into()),
            x if x == VK_BACK.0 => PlatformKey::Named("Backspace".into()),
            x if x == VK_DELETE.0 => PlatformKey::Named("Delete".into()),
            x if x == VK_LEFT.0 => PlatformKey::Named("ArrowLeft".into()),
            x if x == VK_RIGHT.0 => PlatformKey::Named("ArrowRight".into()),
            x if x == VK_UP.0 => PlatformKey::Named("ArrowUp".into()),
            x if x == VK_DOWN.0 => PlatformKey::Named("ArrowDown".into()),
            x if x == VK_HOME.0 => PlatformKey::Named("Home".into()),
            x if x == VK_END.0 => PlatformKey::Named("End".into()),
            x if x == VK_PRIOR.0 => PlatformKey::Named("PageUp".into()),
            x if x == VK_NEXT.0 => PlatformKey::Named("PageDown".into()),
            x if x == VK_INSERT.0 => PlatformKey::Named("Insert".into()),
            x if x == VK_APPS.0 => PlatformKey::Named("ContextMenu".into()),
            x if x == VK_CAPITAL.0 => PlatformKey::Named("CapsLock".into()),
            x if x == VK_SPACE.0 => PlatformKey::Named("Space".into()),
            x if (VK_F1.0..=VK_F24.0).contains(&x) => {
                PlatformKey::Named(format!("F{}", x - VK_F1.0 + 1))
            }
            _ => {
                let mut key_state = [0u8; 256];
                let mut buf = [0u16; 8];
                if unsafe { GetKeyboardState(&mut key_state) }.is_ok() {
                    // 清除 Ctrl/Alt 状态以便快捷键也能得到对应字符键名
                    key_state[usize::from(VK_CONTROL.0)] = 0;
                    key_state[usize::from(VK_MENU.0)] = 0;
                    let len = unsafe {
                        ToUnicode(u32::from(vk), scan_code, Some(&key_state), &mut buf, 0)
                    };
                    if len > 0 {
                        let text = String::from_utf16_lossy(&buf[..len as usize]);
                        if !text.is_empty() && !text.chars().all(|c| c.is_control()) {
                            return PlatformKey::Character(text);
                        }
                    }
                }
                PlatformKey::Other(u32::from(vk))
            }
        }
    }

    fn imm_string(himc: HIMC, index: IME_COMPOSITION_STRING) -> Option<String> {
        let byte_len = unsafe { ImmGetCompositionStringW(himc, index, None, 0) };
        if byte_len <= 0 {
            return None;
        }
        let u16_len = (byte_len as usize) / 2;
        let mut buf = vec![0u16; u16_len];
        let copied = unsafe {
            ImmGetCompositionStringW(
                himc,
                index,
                Some(buf.as_mut_ptr().cast::<c_void>()),
                byte_len as u32,
            )
        };
        if copied <= 0 {
            return None;
        }
        let actual_u16 = (copied as usize) / 2;
        Some(String::from_utf16_lossy(&buf[..actual_u16]))
    }

    /// 当前键盘布局对应的输入法描述，仅用于诊断日志。
    ///
    /// 第三方输入法（搜狗、QQ 拼音等）与系统输入法在 IMM32 兼容层上的行为差异很大：
    /// 有的会持续投递组合串，有的只在最后给一次上屏结果。日志里带上输入法名字，
    /// 才能一眼分辨“代码回归”和“输入法实现差异”。
    fn ime_description() -> String {
        unsafe {
            let mut buf = [0u16; 128];
            let len = ImmGetDescriptionW(GetKeyboardLayout(0), Some(&mut buf));
            String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())])
        }
    }

    thread_local! {
        /// 上一次已投递给宿主的组合串，用于去重。
        ///
        /// 只缓存**预编辑**，不缓存也绝不轮询提交串：ADR 0011 规定平台层只有一条
        /// 提交通道（`WM_IME_COMPOSITION`）。
        static LAST_PREEDIT: std::cell::RefCell<String> =
            const { std::cell::RefCell::new(String::new()) };
    }

    /// 记录一次已经投递过的预编辑，让轮询与消息两条通道看到同一份“已发送”状态。
    fn mark_ime_preedit_delivered(preedit: &str) {
        LAST_PREEDIT.with(|cell| {
            let mut last = cell.borrow_mut();
            last.clear();
            last.push_str(preedit);
        });
    }

    /// 组合串是否发生了变化；变化时同步记录，避免同一份预编辑被重复推送。
    fn preedit_is_new(last: &mut String, comp: &str) -> bool {
        if last == comp {
            return false;
        }
        last.clear();
        last.push_str(comp);
        true
    }

    /// 从输入法上下文补读**组合串**，作为 `WM_IME_COMPOSITION(GCS_COMPSTR)` 的兜底。
    ///
    /// 只读 `GCS_COMPSTR`，绝不读 `GCS_RESULTSTR`。
    ///
    /// 提交串不能轮询：输入法在处理按键时就把结果写进了上下文，而
    /// `WM_IME_COMPOSITION` 是随后才派发的排队消息。轮询永远先读到它，
    /// 于是同一次上屏会被轮询和消息各投递一次（首字变两个词）；输入法在提交后
    /// 频繁发出的通知又会让轮询反复读到同一份结果（疯狂上屏）。
    /// 提交只有一个来源：`WM_IME_COMPOSITION`。
    ///
    /// 组合串则相反，它只活在上下文里，缺了消息就没人补，所以这里保留兜底读取。
    fn sync_ime_preedit(data: &WindowUserData, hwnd: HWND) {
        let (comp, cursor, himc_valid) = unsafe {
            let himc = ImmGetContext(hwnd);
            if himc.is_invalid() {
                (String::new(), -1, false)
            } else {
                let comp = imm_string(himc, GCS_COMPSTR).unwrap_or_default();
                let cursor = ImmGetCompositionStringW(himc, GCS_CURSORPOS, None, 0);
                let _ = ImmReleaseContext(hwnd, himc);
                (comp, cursor, true)
            }
        };
        ime_trace(format!(
            "ime sync himc={himc_valid} comp={comp:?} cursor={cursor}"
        ));

        let changed = LAST_PREEDIT.with(|cell| preedit_is_new(&mut cell.borrow_mut(), &comp));
        if !changed {
            return;
        }
        let selection = if cursor >= 0 {
            let byte_pos = comp
                .char_indices()
                .nth(cursor as usize)
                .map_or(comp.len(), |(idx, _)| idx);
            Some((byte_pos, byte_pos))
        } else {
            None
        };
        data.events
            .borrow_mut()
            .push(PlatformEvent::Ime(ImeEvent::Preedit(comp, selection)));
    }

    /// 是否开启输入法诊断日志。
    ///
    /// 除了环境变量，同时接受 `%TEMP%\unbound-ime.trace` 标记文件：
    /// 用资源管理器启动（非提升权限）时拿不到本进程的环境变量。
    fn ime_trace_enabled() -> bool {
        std::env::var_os("UNBOUND_IME_TRACE").is_some()
            || std::env::temp_dir().join("unbound-ime.trace").exists()
    }

    /// 输入法诊断日志。
    ///
    /// 仅在环境变量 `UNBOUND_IME_TRACE` 存在时追加写入
    /// `%TEMP%\unbound-ime.log`；正常运行时完全不产生输出。
    fn ime_trace(message: impl core::fmt::Display) {
        if !ime_trace_enabled() {
            return;
        }
        use std::io::Write;
        let path = std::env::temp_dir().join("unbound-ime.log");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{message}");
        }
    }

    /// 使用 `AdjustWindowRectExForDpi` 计算指定 DPI 下原生装饰窗口的非客户区边框增量。
    fn compute_win32_frame_extra_for_dpi(hwnd: HWND, decorated: bool, dpi: u32) -> (i32, i32) {
        if !decorated {
            return (0, 0);
        }
        let effective_dpi = if dpi == 0 { 96 } else { dpi };
        let style = WINDOW_STYLE(unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32);
        let ex_style = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32);
        let mut rc = RECT::default();
        if unsafe { AdjustWindowRectExForDpi(&mut rc, style, false, ex_style, effective_dpi) }
            .is_ok()
        {
            crate::win32_window::compute_non_client_frame_extra(
                true,
                (rc.left, rc.top, rc.right, rc.bottom),
                (0, 0),
            )
        } else {
            (0, 0)
        }
    }

    struct WindowUserData {
        decorations: bool,
        resizable: bool,
        /// 是否为无激活越界弹出窗（用于拦截 `WM_MOUSEACTIVATE` 返回 `MA_NOACTIVATE`）。
        is_popup: bool,
        /// 是否启用无激活策略（点击时不抢占前台焦点）。
        no_activate: bool,
        /// 与 `Window` 共享的逻辑 min/max 约束与跨 DPI 一次性防覆写守卫。
        geometry_control: Arc<std::sync::Mutex<crate::win32_window::Win32WindowGeometryControl>>,
        /// 与 `Window` 共享的内容护盾策略、Cloak 状态与 Iconic 占位位图缓存。
        content_shield: Arc<std::sync::Mutex<crate::content_shield::WindowContentShieldControl>>,
        /// 原生装饰窗口的非客户区边框增量（用于 `WM_GETMINMAXINFO` 保证客户区最小/最大尺寸准确）。
        frame_extra_w: std::cell::Cell<i32>,
        frame_extra_h: std::cell::Cell<i32>,
        cursor: Arc<AtomicU32>,
        /// 与 `Window` 共享的鼠标穿透标记，供 `WM_NCHITTEST` 即时返回 `HTTRANSPARENT (-1)`。
        click_through: Arc<AtomicBool>,
        /// 与 `Window` 共享的系统级真全屏标记，避免 `WM_NCCALCSIZE` 将全屏裁切至 `rcWork`。
        fullscreen: Arc<AtomicBool>,
        /// 与 `Window` 共享的拖拽缩放不动边锚点位标志（[`crate::resize::ResizeAnchor`]）。
        resize_anchor: Arc<AtomicU8>,
        /// 与 `Window` / `FrameHitMetrics` 共享的 DirectComposition 轻量回调钩子槽。
        composition_hook: crate::resize::SharedWin32CompositionHook,
        tracking_leave: std::cell::Cell<bool>,
        minimized: std::cell::Cell<bool>,
        last_modifiers: std::cell::Cell<Modifiers>,
        /// 缓存的系统深色模式状态，用于 `WM_SETTINGCHANGE` 去重防抖。
        last_system_dark: std::cell::Cell<Option<bool>>,
        /// 缓存的系统透明效果开关，用于 `WM_SETTINGCHANGE` 去重防抖。
        last_system_transparency: std::cell::Cell<Option<bool>>,
        /// 缓存的系统强调色（sRGB8 RGBA），用于 `WM_SETTINGCHANGE` / `WM_DWMCOLORIZATIONCOLORCHANGED` 去重防抖。
        last_system_accent: std::cell::Cell<Option<[u8; 4]>>,
        /// 缓存的系统高对比度模式状态，用于 `WM_THEMECHANGED` 去重防抖。
        last_high_contrast: std::cell::Cell<Option<bool>>,
        /// 缓存的系统日期时间格式快照，用于 `WM_SETTINGCHANGE("intl")` 去重防抖。
        last_date_time_format: RefCell<Option<crate::system_date_time::PlatformDateTimeFormat>>,
        /// 缓存的窗口所在显示器句柄（`HMONITOR`），用于 `WM_MOVE` / `WM_WINDOWPOSCHANGED` 跨屏检测。
        last_monitor: std::cell::Cell<isize>,
        is_ghost: bool,
        mouse_down_inside: std::cell::Cell<bool>,
        nc_mouse_down_or_sizemove: std::cell::Cell<bool>,
        pressed_mouse_mask: std::cell::Cell<usize>,
        releasing_capture: std::cell::Cell<bool>,
        /// 嵌入式子窗口（`ChildWindowHost` / WebView2 子树）当前是否持焦并要求主窗让渡键盘与 `WM_IME_*`。
        child_focus_yielded: std::cell::Cell<bool>,
        /// 是否已通过 `AddClipboardFormatListener` 注册系统剪贴板变更监听。
        clipboard_listener_registered: std::cell::Cell<bool>,
        /// 是否已通过 `WTSRegisterSessionNotification` 注册系统会话变更通知。
        session_notification_registered: std::cell::Cell<bool>,
        inbound_drop_reg: std::cell::Cell<Option<crate::drag_bridge::InboundDropRegistration>>,
        inbound_drag_events: RefCell<Vec<crate::drag_bridge::InboundDragEvent>>,
        events: RefCell<Vec<PlatformEvent>>,
        redraw_requested: Arc<AtomicBool>,
        destroyed: Arc<AtomicBool>,
    }

    struct WindowDropSink {
        hwnd: isize,
        user_data: std::rc::Weak<WindowUserData>,
    }

    impl crate::drag_bridge::InboundDropSink for WindowDropSink {
        fn negotiate(
            &self,
            pos: Option<(f32, f32)>,
            ctx: &crate::drag_bridge::ExternalDragContext,
            payload: &crate::drag_bridge::PlatformDragPayload,
        ) -> crate::drag_bridge::DropEffect {
            if let Some(negotiator) = crate::drag_bridge::lookup_inbound_drop_negotiator(self.hwnd)
            {
                negotiator(pos, ctx, payload)
            } else {
                crate::drag_bridge::negotiate_drop_effect(
                    ctx,
                    crate::drag_bridge::TargetDropCapabilities::default(),
                    crate::drag_bridge::ExternalDropPolicy::default(),
                )
            }
        }

        fn on_hover(&self, event: crate::drag_bridge::InboundDragEvent) {
            let Some(data) = self.user_data.upgrade() else {
                return;
            };
            // 单轨入站拖放：仅推送唯一权威 InboundDragEvent，严禁重复派发 PlatformEvent::FileHover。
            data.inbound_drag_events.borrow_mut().push(event);
            data.redraw_requested.store(true, Ordering::Release);
        }

        fn on_leave(&self) {
            let Some(data) = self.user_data.upgrade() else {
                return;
            };
            // 单轨入站拖放：离开取消统一经 InboundDragPhase::Leave 派发。
            data.inbound_drag_events
                .borrow_mut()
                .push(crate::drag_bridge::InboundDragEvent::leave());
            data.redraw_requested.store(true, Ordering::Release);
        }

        fn on_drop(&self, event: crate::drag_bridge::InboundDragEvent) {
            let Some(data) = self.user_data.upgrade() else {
                return;
            };
            // 单轨入站拖放：仅推送唯一权威 InboundDragEvent，严禁重复派发 PlatformEvent::FileDrop。
            data.inbound_drag_events.borrow_mut().push(event);
            data.redraw_requested.store(true, Ordering::Release);
        }
    }

    /// 探测指定 Win32 窗口是否处于最小化、`DWMWA_CLOAKED` 或被上方至多 64 层不透明窗口完全遮挡。
    fn probe_window_occluded(hwnd: HWND) -> bool {
        crate::overlay_host::probe_hwnd_occluded(hwnd.0 as isize)
    }

    /// 在 `WndProc` 同步消息回调内执行自动内容护盾策略（仅对显式启用策略的窗口生效）。
    fn apply_sync_content_shield_trigger(
        hwnd: HWND,
        content_shield: &std::sync::Mutex<crate::content_shield::WindowContentShieldControl>,
        trigger: crate::content_shield::ContentShieldTrigger,
    ) {
        let decision = match content_shield.lock() {
            Ok(mut ctrl) => ctrl.apply_sync_trigger(trigger),
            Err(_) => return,
        };
        if !decision.is_active() {
            return;
        }
        let hwnd_raw = hwnd.0 as isize;
        if decision.apply_cloak {
            let _ = crate::content_shield::set_window_dwm_cloaked(hwnd_raw, true);
        }
        if decision.activate_iconic_placeholder {
            let _ = crate::content_shield::set_window_iconic_representation(hwnd_raw, true);
        }
    }

    /// 处理 `WM_DWMSENDICONICTHUMBNAIL` 与 `WM_DWMSENDICONICLIVEPREVIEWBITMAP`：
    /// 仅在窗口启用 Iconic 自定义占位时从纯内存缓存获取或轻量光栅化 BGRA 位图并提交 DWM。
    fn handle_dwm_iconic_bitmap_request(
        hwnd: HWND,
        content_shield: &std::sync::Mutex<crate::content_shield::WindowContentShieldControl>,
        is_live_preview: bool,
        lparam: LPARAM,
    ) -> bool {
        let (target_w, target_h) = if is_live_preview {
            let mut rc = RECT::default();
            if unsafe { GetClientRect(hwnd, &mut rc) }.is_ok()
                && rc.right > rc.left
                && rc.bottom > rc.top
            {
                ((rc.right - rc.left) as u32, (rc.bottom - rc.top) as u32)
            } else {
                crate::content_shield::DEFAULT_ICONIC_LIVE_PREVIEW_SIZE
            }
        } else {
            crate::content_shield::decode_dwm_iconic_thumbnail_max_size(lparam.0)
        };

        let bitmap = {
            let Ok(mut ctrl) = content_shield.lock() else {
                return false;
            };
            if !ctrl.iconic_representation_enabled {
                return false;
            }
            let spec = ctrl.iconic_spec;
            ctrl.iconic_cache
                .get_or_render(spec, target_w, target_h)
                .clone()
        };

        if is_live_preview {
            let _ = crate::content_shield::win32::submit_iconic_live_preview(hwnd, &bitmap);
        } else {
            let _ = crate::content_shield::win32::submit_iconic_thumbnail(hwnd, &bitmap);
        }
        true
    }

    /// 判定当前是否应由嵌入式子窗口独占键盘与 `WM_IME_*` 消息。
    ///
    /// 同时检查 `WindowUserData::child_focus_yielded` 标记与系统实时焦点 `GetFocus()` 是否落在
    /// 本窗口的 `WS_CHILD` 子孙树内，确保子窗口持焦期间主窗消息循环绝不吞噬键盘或中文 IME 消息。
    fn is_child_focus_yielded(hwnd: HWND, data: &WindowUserData) -> bool {
        // SAFETY: GetFocus 为无副作用的线程局部 Win32 查询；仅在返回非空句柄且与本窗不同时调用 IsChild。
        let focused = unsafe { GetFocus() };
        if !focused.0.is_null() {
            if focused != hwnd && unsafe { IsChild(hwnd, focused) }.as_bool() {
                data.child_focus_yielded.set(true);
                return true;
            }
            // 系统实时焦点已明确落在非子孙窗口（主窗口自身或其他同线程窗口），撤销陈旧让渡态。
            data.child_focus_yielded.set(false);
            return false;
        }
        data.child_focus_yielded.get()
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        crate::crash_guard::guard_ffi_callback(
            "wnd_proc",
            || format!("hwnd=0x{:X} msg=0x{msg:04X}", hwnd.0 as usize),
            || {
                // SAFETY: 参数由 Win32 消息分发器直接传入，转发至内部处理函数。
                unsafe { wnd_proc_inner(hwnd, msg, wparam, lparam) }
            },
            || {
                // 模态缩放或拖拽循环中捕获 panic 后投递 `WM_CANCELMODE`，促使其立即退出并回到主循环上报。
                // SAFETY: `PostMessageW` 异步投递标准取消模态消息，无重入风险。
                let _ = unsafe { PostMessageW(Some(hwnd), WM_CANCELMODE, WPARAM(0), LPARAM(0)) };
                LRESULT(0)
            },
        )
    }

    unsafe fn wnd_proc_inner(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_NCCREATE {
            let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
            if !cs.lpCreateParams.is_null() {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
                }
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }

        let user_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const WindowUserData;
        if user_ptr.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        let data = unsafe { &*user_ptr };

        if (0x0281..=0x0291).contains(&msg) || (0x0100..=0x0110).contains(&msg) {
            ime_trace(format!("ime msg=0x{msg:04X} wparam=0x{:X}", wparam.0));
        }

        match msg {
            WM_NCCALCSIZE => {
                let is_iconic = unsafe { IsIconic(hwnd) }.as_bool();
                let is_zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
                let is_fullscreen = data.fullscreen.load(Ordering::Acquire);
                let anchor = crate::resize::ResizeAnchor::from_bits(
                    data.resize_anchor.load(Ordering::Acquire),
                );
                match resolve_borderless_nccalcsize_action(
                    data.decorations,
                    is_iconic,
                    is_fullscreen,
                    is_zoomed,
                    wparam.0 != 0,
                    anchor,
                ) {
                    BorderlessNcCalcSizeAction::PassThrough => {
                        // 最小化图标态或带原生装饰窗口交回系统默认计算，
                        // 避免无边框窗口把 160x28/194x32 图标框误当成客户区导致恢复首帧缩到左上角。
                        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                    }
                    BorderlessNcCalcSizeAction::ReturnZero => {
                        // 系统级真全屏或无边框 wparam == 0 时统一按零非客户区返回 0。
                        LRESULT(0)
                    }
                    BorderlessNcCalcSizeAction::AdjustAndReturn { wvr_flags } => {
                        if is_zoomed {
                            let params = unsafe { &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS) };
                            let monitor =
                                unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
                            let mut mi = MONITORINFO {
                                cbSize: core::mem::size_of::<MONITORINFO>() as u32,
                                ..Default::default()
                            };
                            if unsafe { GetMonitorInfoW(monitor, &mut mi) }.as_bool() {
                                params.rgrc[0] = mi.rcWork;
                            }
                        } else if anchor.is_active() {
                            let params = unsafe { &*(lparam.0 as *const NCCALCSIZE_PARAMS) };
                            if let Some((dx, dy)) = crate::resize::compute_nccalcsize_anchor_offset(
                                anchor,
                                params.rgrc[1].left,
                                params.rgrc[1].top,
                                params.rgrc[0].left,
                                params.rgrc[0].top,
                            ) && let Some(hook) =
                                crate::resize::load_composition_hook(&data.composition_hook)
                            {
                                hook.set_visual_offset(dx, dy);
                            }
                        }
                        LRESULT(wvr_flags)
                    }
                }
            }
            WM_NCPAINT | WM_ERASEBKGND | WM_NCACTIVATE | WM_SETTEXT | WM_SETICON
            | WM_NCUAHDRAWCAPTION | WM_NCUAHDRAWFRAME => {
                match resolve_borderless_nc_action(msg, data.decorations) {
                    BorderlessNcAction::Return(code) => LRESULT(code),
                    BorderlessNcAction::PassThroughWithoutCaption => {
                        if msg == WM_NCACTIVATE {
                            if unsafe { IsIconic(hwnd) }.as_bool() {
                                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                            }
                            let lock_active =
                                crate::win32_frame::win32::is_mica_active_locked(hwnd.0 as isize);
                            let effective_wparam = if lock_active { WPARAM(1) } else { wparam };
                            unsafe {
                                crate::win32_frame::win32::call_def_without_caption_style(
                                    hwnd,
                                    msg,
                                    effective_wparam,
                                    LPARAM(-1),
                                    |h, m, w, l| DefWindowProcW(h, m, w, l),
                                )
                            }
                        } else {
                            // WM_SETTEXT / WM_SETICON：临时摘除 WS_CAPTION 透传默认过程，
                            // 保留标题与任务栏图标更新同时跳过经典标题栏 GDI 绘制。
                            unsafe {
                                crate::win32_frame::win32::call_def_without_caption_style(
                                    hwnd,
                                    msg,
                                    wparam,
                                    lparam,
                                    |h, m, w, l| DefWindowProcW(h, m, w, l),
                                )
                            }
                        }
                    }
                    BorderlessNcAction::PassThrough => unsafe {
                        DefWindowProcW(hwnd, msg, wparam, lparam)
                    },
                }
            }
            WM_PAINT => {
                // 显式拦截 WM_PAINT：通过 ValidateRect 清除脏区并返回 0，
                // 严禁透传 DefWindowProcW 触发 BeginPaint/EndPaint 触碰 CS_OWNDC GDI 重定向表面。
                let is_iconic = unsafe { IsIconic(hwnd) }.as_bool();
                let is_destroyed = data.destroyed.load(Ordering::Acquire);
                let _ = unsafe { ValidateRect(Some(hwnd), None) };
                if matches!(
                    resolve_win32_paint_action(is_iconic, is_destroyed),
                    Win32PaintAction::ValidateAndRequestRedraw
                ) {
                    data.redraw_requested.store(true, Ordering::Release);
                }
                LRESULT(0)
            }
            WM_NCHITTEST => {
                if win32_nchittest_passthrough(data.click_through.load(Ordering::Acquire)).is_some()
                {
                    return LRESULT(HTTRANSPARENT as isize);
                }
                if data.fullscreen.load(Ordering::Acquire) {
                    return LRESULT(HTCLIENT as isize);
                }
                if !data.decorations {
                    if !data.resizable || unsafe { IsZoomed(hwnd) }.as_bool() {
                        // 最大化或不可缩放无边框窗一律返回 HTCLIENT，严禁返回 HTCAPTION。
                        return LRESULT(HTCLIENT as isize);
                    }
                    let screen_x = (lparam.0 & 0xFFFF) as i16 as i32;
                    let screen_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    let mut pt = POINT {
                        x: screen_x,
                        y: screen_y,
                    };
                    if unsafe { ScreenToClient(hwnd, &mut pt) }.as_bool() {
                        let mut client_rect = RECT::default();
                        if unsafe { GetClientRect(hwnd, &mut client_rect) }.is_ok() {
                            let scale =
                                crate::win32_window::win32::scale_factor(hwnd.0 as isize).max(0.5);
                            let border = (6.0 * scale).round().max(4.0) as i32;
                            let corner = (16.0 * scale).round().max(8.0) as i32;
                            let caption_btn_h = (48.0 * scale).round() as i32;
                            let caption_btn_w = (3.0 * 46.0 * scale).round() as i32;
                            let in_caption_buttons =
                                pt.y < caption_btn_h && pt.x > client_rect.right - caption_btn_w;

                            if !in_caption_buttons {
                                let on_left = pt.x < border;
                                let on_right = pt.x >= client_rect.right - border;
                                let on_top = pt.y < border;
                                let on_bottom = pt.y >= client_rect.bottom - border;

                                let in_left_corner = pt.x < corner;
                                let in_right_corner = pt.x >= client_rect.right - corner;
                                let in_top_corner = pt.y < corner;
                                let in_bottom_corner = pt.y >= client_rect.bottom - corner;

                                if (on_top && in_left_corner) || (on_left && in_top_corner) {
                                    return LRESULT(HTTOPLEFT as isize);
                                }
                                if (on_top && in_right_corner) || (on_right && in_top_corner) {
                                    return LRESULT(HTTOPRIGHT as isize);
                                }
                                if (on_bottom && in_left_corner) || (on_left && in_bottom_corner) {
                                    return LRESULT(HTBOTTOMLEFT as isize);
                                }
                                if (on_bottom && in_right_corner) || (on_right && in_bottom_corner)
                                {
                                    return LRESULT(HTBOTTOMRIGHT as isize);
                                }
                                if on_top {
                                    return LRESULT(HTTOP as isize);
                                }
                                if on_bottom {
                                    return LRESULT(HTBOTTOM as isize);
                                }
                                if on_left {
                                    return LRESULT(HTLEFT as isize);
                                }
                                if on_right {
                                    return LRESULT(HTRIGHT as isize);
                                }
                            }
                        }
                    }
                    return LRESULT(HTCLIENT as isize);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_MOUSEACTIVATE => {
                if data.is_popup || data.no_activate {
                    // 越界原生弹出窗或无激活浮窗绝不抢占主窗口键盘焦点与输入法组合上下文。
                    return LRESULT(MA_NOACTIVATE as isize);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_CLOSE => {
                data.events.borrow_mut().push(PlatformEvent::CloseRequested);
                LRESULT(0)
            }
            WM_NCLBUTTONDOWN => {
                data.nc_mouse_down_or_sizemove.set(true);
                let ht = wparam.0 as u32;
                if !data.decorations && matches!(ht, HTMINBUTTON | HTMAXBUTTON | HTCLOSE) {
                    // 阻止无 WS_CAPTION 窗口在点击自定义按钮时绘制旧式 GDI 按钮，
                    // 在 WM_NCLBUTTONUP 中完成最小化/最大化/关闭。
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_NCLBUTTONUP => {
                data.nc_mouse_down_or_sizemove.set(false);
                data.resize_anchor.store(
                    crate::resize::ResizeAnchor::NONE.to_bits(),
                    Ordering::Release,
                );
                let ht = wparam.0 as u32;
                if ht == HTCLOSE {
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                    return LRESULT(0);
                }
                if ht == HTMINBUTTON {
                    let policy = data
                        .content_shield
                        .lock()
                        .map(|ctrl| ctrl.policy)
                        .unwrap_or_default();
                    match super::resolve_win32_nc_min_button_action(data.decorations, policy) {
                        super::Win32NcMinButtonAction::EmitMinimizeRequested => {
                            data.events
                                .borrow_mut()
                                .push(PlatformEvent::MinimizeRequested);
                            let _ = unsafe {
                                PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0))
                            };
                            return LRESULT(0);
                        }
                        super::Win32NcMinButtonAction::DirectMinimize => {
                            let _ = unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
                            return LRESULT(0);
                        }
                        super::Win32NcMinButtonAction::PassThrough => {}
                    }
                }
                if !data.decorations && ht == HTMAXBUTTON {
                    let cmd = if unsafe { IsZoomed(hwnd) }.as_bool() {
                        SW_RESTORE
                    } else {
                        SW_MAXIMIZE
                    };
                    let _ = unsafe { ShowWindow(hwnd, cmd) };
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_DESTROY => {
                data.resize_anchor.store(
                    crate::resize::ResizeAnchor::NONE.to_bits(),
                    Ordering::Release,
                );
                if data.clipboard_listener_registered.replace(false) {
                    let _ = unsafe { RemoveClipboardFormatListener(hwnd) };
                }
                if data.session_notification_registered.replace(false) {
                    let _ = unsafe { WTSUnRegisterSessionNotification(hwnd) };
                }
                crate::win32_frame::unregister_borderless_dwm_config(hwnd.0 as isize);
                if let Some(reg) = data.inbound_drop_reg.take() {
                    crate::drag_bridge::revoke_inbound_drop_bridge(hwnd.0 as isize, reg);
                }
                data.destroyed.store(true, Ordering::Release);
                unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_GETMINMAXINFO => {
                let constraints = data
                    .geometry_control
                    .lock()
                    .map(|ctrl| ctrl.constraints)
                    .unwrap_or_default();
                let scale = crate::win32_window::win32::scale_factor(hwnd.0 as isize);
                let track = crate::win32_window::compute_win32_minmax_track_sizes(
                    constraints,
                    scale,
                    data.decorations,
                    data.frame_extra_w.get(),
                    data.frame_extra_h.get(),
                );
                if track.has_any() {
                    let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                    if let Some(min_x) = track.min_track_x {
                        info.ptMinTrackSize.x = min_x;
                    }
                    if let Some(min_y) = track.min_track_y {
                        info.ptMinTrackSize.y = min_y;
                    }
                    if let Some(max_x) = track.max_track_x {
                        info.ptMaxTrackSize.x = max_x;
                    }
                    if let Some(max_y) = track.max_track_y {
                        info.ptMaxTrackSize.y = max_y;
                    }
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_ENTERSIZEMOVE => {
                // 用户开始手动拖拽/缩放时主动失效程序化跨 DPI 防覆写守卫，确保原生拖拽缩放体验不受影响。
                if let Ok(mut ctrl) = data.geometry_control.lock() {
                    ctrl.programmatic_bounds_guard.invalidate();
                }
                data.nc_mouse_down_or_sizemove.set(true);
                MainLoopHeartbeat::global().push_modal_loop();
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SIZING => {
                if let Some(anchor) = crate::resize::ResizeAnchor::from_wmsz(wparam.0) {
                    data.resize_anchor
                        .store(anchor.to_bits(), Ordering::Release);
                    data.nc_mouse_down_or_sizemove.set(true);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_EXITSIZEMOVE => {
                data.nc_mouse_down_or_sizemove.set(false);
                data.resize_anchor.store(
                    crate::resize::ResizeAnchor::NONE.to_bits(),
                    Ordering::Release,
                );
                MainLoopHeartbeat::global().pop_modal_loop();
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_ENTERMENULOOP => {
                MainLoopHeartbeat::global().push_modal_loop();
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_EXITMENULOOP => {
                MainLoopHeartbeat::global().pop_modal_loop();
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SIZE => {
                let size_type = wparam.0 as u32;
                let width = (lparam.0 & 0xFFFF) as u32;
                let height = ((lparam.0 >> 16) & 0xFFFF) as u32;
                let is_iconic = size_type != SIZE_MINIMIZED && unsafe { IsIconic(hwnd) }.as_bool();
                let mut minimized_state = data.minimized.get();
                let transition = super::enqueue_win32_size_event(
                    &mut data.events.borrow_mut(),
                    &mut minimized_state,
                    size_type,
                    width,
                    height,
                    is_iconic,
                );
                data.minimized.set(minimized_state);
                match transition {
                    super::Win32SizeTransition::EnteredMinimized => {
                        apply_sync_content_shield_trigger(
                            hwnd,
                            &data.content_shield,
                            crate::content_shield::ContentShieldTrigger::Minimized,
                        );
                        let _ =
                            unsafe { PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0)) };
                    }
                    super::Win32SizeTransition::NoOp => {}
                    super::Win32SizeTransition::Updated {
                        was_minimized,
                        exited_minimized,
                        resized,
                    } => {
                        if exited_minimized {
                            let _ = crate::win32_frame::win32::resync_dwm_glass_margins_if_needed(
                                hwnd.0 as isize,
                                crate::win32_frame::DwmMarginResyncTrigger::SizeEvent {
                                    was_minimized,
                                    size_type,
                                },
                            );
                        }
                        if resized {
                            data.redraw_requested.store(true, Ordering::Release);
                            let in_modal = MainLoopHeartbeat::global().snapshot().phase
                                == MainLoopPhase::ModalLoop;
                            if super::should_post_wake_on_size_change(width, height, in_modal) {
                                let _ = unsafe {
                                    PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0))
                                };
                            }
                            trigger_modal_immediate_frame(hwnd);
                        }
                    }
                }
                LRESULT(0)
            }
            WM_WTSSESSION_CHANGE => {
                if let Some(session_event) = super::classify_wts_session_change(wparam.0) {
                    if session_event == crate::window::SystemSessionEvent::SessionLocked {
                        apply_sync_content_shield_trigger(
                            hwnd,
                            &data.content_shield,
                            crate::content_shield::ContentShieldTrigger::SessionLocked,
                        );
                    }
                    push_coalesced_event(
                        &mut data.events.borrow_mut(),
                        PlatformEvent::SystemSession(session_event),
                    );
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0)) };
                }
                LRESULT(0)
            }
            WM_POWERBROADCAST => {
                if let Some(power_event) = super::classify_power_broadcast(wparam.0) {
                    if power_event == crate::window::SystemSessionEvent::PowerSuspending {
                        apply_sync_content_shield_trigger(
                            hwnd,
                            &data.content_shield,
                            crate::content_shield::ContentShieldTrigger::PowerSuspending,
                        );
                    }
                    push_coalesced_event(
                        &mut data.events.borrow_mut(),
                        PlatformEvent::SystemSession(power_event),
                    );
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0)) };
                }
                // Win32 规范要求应用程序对 WM_POWERBROADCAST 返回 TRUE(1) 以允许电源状态转换。
                LRESULT(1)
            }
            crate::content_shield::WIN32_WM_DWMSENDICONICTHUMBNAIL => {
                if handle_dwm_iconic_bitmap_request(hwnd, &data.content_shield, false, lparam) {
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            crate::content_shield::WIN32_WM_DWMSENDICONICLIVEPREVIEWBITMAP => {
                if handle_dwm_iconic_bitmap_request(hwnd, &data.content_shield, true, lparam) {
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_MOVE => {
                // `WM_MOVE` 的 lParam 是客户区左上角的屏幕物理坐标，本身不改变窗口尺寸与内部布局。
                // 拖拽左/上边框缩放时 Windows 会先派发 `WM_MOVE` 再紧跟 `WM_SIZE`；此处仅原地合并
                // 位置事件，不立即同步刷帧，由紧随其后的 `WM_SIZE` 或退出模态后的主循环统一消费。
                let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
                push_coalesced_event(&mut data.events.borrow_mut(), PlatformEvent::Moved { x, y });
                check_and_emit_monitor_change(hwnd, data);
                LRESULT(0)
            }
            WM_WINDOWPOSCHANGED => {
                check_and_emit_monitor_change(hwnd, data);
                // 必须继续交由 `DefWindowProcW` 派生 `WM_SIZE` 与 `WM_MOVE`。
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_CLIPBOARDUPDATE => {
                let sequence_number = u64::from(unsafe { GetClipboardSequenceNumber() });
                data.events
                    .borrow_mut()
                    .push(PlatformEvent::ClipboardChanged { sequence_number });
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                data.events
                    .borrow_mut()
                    .push(PlatformEvent::DisplayTopologyChanged);
                data.redraw_requested.store(true, Ordering::Release);
                check_and_emit_monitor_change(hwnd, data);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_DWMCOLORIZATIONCOLORCHANGED => {
                if let Some(color) = crate::system_accent::read_system_accent_srgb8()
                    && data.last_system_accent.get() != Some(color)
                {
                    data.last_system_accent.set(Some(color));
                    data.events
                        .borrow_mut()
                        .push(PlatformEvent::SystemAccentChanged { color });
                    data.redraw_requested.store(true, Ordering::Release);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_THEMECHANGED => {
                let mut events = data.events.borrow_mut();
                let dark = is_system_dark_mode();
                if data.last_system_dark.get() != Some(dark) {
                    data.last_system_dark.set(Some(dark));
                    events.push(PlatformEvent::ThemeChanged { dark });
                }
                let high_contrast = is_system_high_contrast();
                if data.last_high_contrast.get() != Some(high_contrast) {
                    data.last_high_contrast.set(Some(high_contrast));
                    events.push(PlatformEvent::HighContrastChanged {
                        enabled: high_contrast,
                    });
                }
                if let Some(color) = crate::system_accent::read_system_accent_srgb8()
                    && data.last_system_accent.get() != Some(color)
                {
                    data.last_system_accent.set(Some(color));
                    events.push(PlatformEvent::SystemAccentChanged { color });
                }
                drop(events);
                data.redraw_requested.store(true, Ordering::Release);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_DPICHANGED => {
                let new_dpi = (wparam.0 & 0xFFFF) as u32;
                let scale = if new_dpi == 0 {
                    1.0
                } else {
                    f64::from(new_dpi) / 96.0
                };
                // 跨 DPI 时通过 `AdjustWindowRectExForDpi` 同步刷新有装饰窗口的非客户区边框差值。
                let (extra_w, extra_h) =
                    compute_win32_frame_extra_for_dpi(hwnd, data.decorations, new_dpi);
                data.frame_extra_w.set(extra_w);
                data.frame_extra_h.set(extra_h);

                data.events
                    .borrow_mut()
                    .push(PlatformEvent::ScaleFactorChanged(scale));
                data.redraw_requested.store(true, Ordering::Release);

                let decision = data
                    .geometry_control
                    .lock()
                    .map(|mut ctrl| {
                        ctrl.programmatic_bounds_guard.on_dpi_changed(
                            Instant::now(),
                            crate::win32_window::DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL,
                        )
                    })
                    .unwrap_or(crate::win32_window::DpiChangeBoundsDecision::UseSystemSuggested);

                let (wake_w, wake_h) = match decision {
                    crate::win32_window::DpiChangeBoundsDecision::PreserveProgrammaticRect(
                        target_rect,
                    ) => {
                        // 守卫命中：拒收系统 `suggested` 矩形，保持程序化目标外框并已在上方消费守卫。
                        (target_rect.width.max(1), target_rect.height.max(1))
                    }
                    crate::win32_window::DpiChangeBoundsDecision::UseSystemSuggested => {
                        let suggested = unsafe { &*(lparam.0 as *const RECT) };
                        let sug_w = (suggested.right - suggested.left).max(0) as u32;
                        let sug_h = (suggested.bottom - suggested.top).max(0) as u32;
                        unsafe {
                            let _ = SetWindowPos(
                                hwnd,
                                None,
                                suggested.left,
                                suggested.top,
                                suggested.right - suggested.left,
                                suggested.bottom - suggested.top,
                                SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                        }
                        (sug_w.max(1), sug_h.max(1))
                    }
                };
                let _ = crate::win32_frame::win32::resync_dwm_glass_margins_if_needed(
                    hwnd.0 as isize,
                    crate::win32_frame::DwmMarginResyncTrigger::DpiChanged,
                );
                let in_modal =
                    MainLoopHeartbeat::global().snapshot().phase == MainLoopPhase::ModalLoop;
                if super::should_post_wake_on_size_change(wake_w, wake_h, in_modal) {
                    unsafe {
                        let _ = PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0));
                    }
                }
                LRESULT(0)
            }
            WM_ACTIVATE => {
                // 顶层窗口失活（如 Alt+Tab 切走）时撤销子窗口焦点让渡态，防止切回后残留陈旧状态。
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    data.child_focus_yielded.set(false);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SETFOCUS => {
                // 主窗口重新获焦：立即撤销嵌入式子窗口焦点让渡态，恢复主画布快捷键与 IME。
                data.child_focus_yielded.set(false);
                refresh_modifiers(data);
                data.events.borrow_mut().push(PlatformEvent::Focused(true));
                LRESULT(0)
            }
            WM_KILLFOCUS => {
                data.nc_mouse_down_or_sizemove.set(false);
                data.resize_anchor.store(
                    crate::resize::ResizeAnchor::NONE.to_bits(),
                    Ordering::Release,
                );
                // 若焦点流向本窗口的嵌入式子窗口（例如 ChildWindowHost / WebView2），激活焦点与 IME 让渡态。
                let next_focus = HWND(wparam.0 as *mut c_void);
                let yielded_to_child = !next_focus.0.is_null()
                    && next_focus != hwnd
                    && unsafe { IsChild(hwnd, next_focus) }.as_bool();
                data.child_focus_yielded.set(yielded_to_child);
                crate::win32_window::win32::destroy_win32_caret();
                data.events.borrow_mut().push(PlatformEvent::Focused(false));
                LRESULT(0)
            }
            WM_SHOWWINDOW => {
                data.events
                    .borrow_mut()
                    .push(PlatformEvent::VisibilityChanged(wparam.0 != 0));
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SYSCOLORCHANGE => {
                if super::should_emit_wallpaper_changed_for_message(msg, wparam.0, None) {
                    data.events
                        .borrow_mut()
                        .push(PlatformEvent::WallpaperChanged);
                    data.redraw_requested.store(true, Ordering::Release);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SETTINGCHANGE => {
                let area = read_setting_change_area(lparam);
                let is_wallpaper = super::should_emit_wallpaper_changed_for_message(
                    msg,
                    wparam.0,
                    area.as_deref(),
                );
                let check_appearance = area.is_none()
                    || area.as_deref().is_some_and(|s| {
                        s.eq_ignore_ascii_case("ImmersiveColorSet")
                            || s.eq_ignore_ascii_case("Policy")
                            || s.eq_ignore_ascii_case("Desktop")
                    });
                let mut events = data.events.borrow_mut();
                if is_wallpaper {
                    events.push(PlatformEvent::WallpaperChanged);
                }
                if check_appearance {
                    let dark = is_system_dark_mode();
                    if data.last_system_dark.get() != Some(dark) {
                        data.last_system_dark.set(Some(dark));
                        events.push(PlatformEvent::ThemeChanged { dark });
                    }
                    if let Some(enabled) = crate::win32_frame::system_prefers_transparency()
                        && data.last_system_transparency.get() != Some(enabled)
                    {
                        data.last_system_transparency.set(Some(enabled));
                        events.push(PlatformEvent::TransparencyChanged { enabled });
                    }
                    if let Some(color) = crate::system_accent::read_system_accent_srgb8()
                        && data.last_system_accent.get() != Some(color)
                    {
                        data.last_system_accent.set(Some(color));
                        events.push(PlatformEvent::SystemAccentChanged { color });
                    }
                }
                if super::should_check_locale_format_for_message(msg, area.as_deref()) {
                    let current = crate::system_date_time::system_date_time_format();
                    if super::update_cached_date_time_format(
                        &mut data.last_date_time_format.borrow_mut(),
                        current,
                    ) {
                        events.push(PlatformEvent::LocaleFormatChanged);
                        data.redraw_requested.store(true, Ordering::Release);
                    }
                }
                drop(events);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SETCURSOR => {
                if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                    let icon = CursorIcon::from_u32(data.cursor.load(Ordering::Acquire));
                    crate::win32_window::win32::apply_cursor(icon);
                    return LRESULT(1);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_MOUSEMOVE => {
                if !data.tracking_leave.get() {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: core::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = unsafe { TrackMouseEvent(&mut tme) };
                    data.tracking_leave.set(true);
                }
                let has_capture = unsafe { GetCapture() } == hwnd;
                if has_capture || data.mouse_down_inside.get() || data.pressed_mouse_mask.get() != 0
                {
                    let heal = resolve_mouse_move_heal(
                        wparam.0,
                        has_capture,
                        data.mouse_down_inside.get(),
                        data.pressed_mouse_mask.get(),
                    );
                    data.pressed_mouse_mask.set(heal.next_pressed_mask);
                    data.mouse_down_inside.set(heal.next_mouse_down_inside);
                    if heal.should_release_capture {
                        data.releasing_capture.set(true);
                        let _ = unsafe { ReleaseCapture() };
                        data.releasing_capture.set(false);
                    }
                    if heal.emit_capture_lost || !heal.released_buttons.is_empty() {
                        let mut events = data.events.borrow_mut();
                        if heal.emit_capture_lost {
                            events.push(PlatformEvent::CaptureLost);
                        }
                        for button in heal.released_buttons {
                            events.push(PlatformEvent::MouseInput {
                                state: ButtonState::Released,
                                button,
                            });
                        }
                    }
                }
                let x = (lparam.0 & 0xFFFF) as i16 as f64;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f64;
                push_coalesced_event(
                    &mut data.events.borrow_mut(),
                    PlatformEvent::CursorMoved { x, y },
                );
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                data.tracking_leave.set(false);
                let has_capture = unsafe { GetCapture() } == hwnd;
                let mut pt = POINT::default();
                let mut rect = RECT::default();
                let inside_client = unsafe {
                    GetCursorPos(&mut pt).is_ok()
                        && ScreenToClient(hwnd, &mut pt).as_bool()
                        && GetClientRect(hwnd, &mut rect).is_ok()
                        && pt.x >= rect.left
                        && pt.x < rect.right
                        && pt.y >= rect.top
                        && pt.y < rect.bottom
                };
                if !should_suppress_mouse_leave(has_capture, inside_client) {
                    data.events
                        .borrow_mut()
                        .push(PlatformEvent::CursorMoved { x: -1.0, y: -1.0 });
                }
                LRESULT(0)
            }
            WM_NCMOUSEMOVE => {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: core::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = unsafe { TrackMouseEvent(&mut tme) };
                let screen_x = (lparam.0 & 0xFFFF) as i16 as i32;
                let screen_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut pt = POINT {
                    x: screen_x,
                    y: screen_y,
                };
                if unsafe { ScreenToClient(hwnd, &mut pt).as_bool() } {
                    data.events.borrow_mut().push(PlatformEvent::CursorMoved {
                        x: pt.x as f64,
                        y: pt.y as f64,
                    });
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_NCMOUSELEAVE => {
                let has_capture = unsafe { GetCapture() } == hwnd;
                let mut pt = POINT::default();
                let mut rect = RECT::default();
                let inside_client = unsafe {
                    GetCursorPos(&mut pt).is_ok()
                        && ScreenToClient(hwnd, &mut pt).as_bool()
                        && GetClientRect(hwnd, &mut rect).is_ok()
                        && pt.x >= rect.left
                        && pt.x < rect.right
                        && pt.y >= rect.top
                        && pt.y < rect.bottom
                };
                if should_emit_nc_mouse_leave_sentinel(has_capture, inside_client) {
                    data.events
                        .borrow_mut()
                        .push(PlatformEvent::CursorMoved { x: -1.0, y: -1.0 });
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_CANCELMODE => {
                let has_capture = unsafe { GetCapture() } == hwnd;
                let plan = resolve_cancel_mode_action(
                    has_capture,
                    data.mouse_down_inside.get(),
                    data.pressed_mouse_mask.get(),
                );
                data.mouse_down_inside.set(false);
                data.nc_mouse_down_or_sizemove.set(false);
                data.resize_anchor.store(
                    crate::resize::ResizeAnchor::NONE.to_bits(),
                    Ordering::Release,
                );
                data.pressed_mouse_mask.set(0);
                data.tracking_leave.set(false);
                if plan.release_capture {
                    data.releasing_capture.set(true);
                    let _ = unsafe { ReleaseCapture() };
                    data.releasing_capture.set(false);
                }
                if plan.emit_capture_lost {
                    data.events.borrow_mut().push(PlatformEvent::CaptureLost);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_CAPTURECHANGED => {
                data.mouse_down_inside.set(false);
                data.nc_mouse_down_or_sizemove.set(false);
                data.resize_anchor.store(
                    crate::resize::ResizeAnchor::NONE.to_bits(),
                    Ordering::Release,
                );
                data.pressed_mouse_mask.set(0);
                data.tracking_leave.set(false);
                let new_capture_is_self = lparam.0 == hwnd.0 as isize;
                if should_emit_capture_lost_with_drag(
                    data.releasing_capture.get(),
                    new_capture_is_self,
                    is_outbound_drag_capture_isolated(),
                ) {
                    data.events.borrow_mut().push(PlatformEvent::CaptureLost);
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                refresh_modifiers(data);
                data.mouse_down_inside.set(true);
                data.pressed_mouse_mask
                    .set(data.pressed_mouse_mask.get() | MK_LBUTTON_MASK);
                let _ = unsafe { SetCapture(hwnd) };
                data.events.borrow_mut().push(PlatformEvent::MouseInput {
                    state: ButtonState::Pressed,
                    button: MouseButton::Left,
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                refresh_modifiers(data);
                data.mouse_down_inside.set(false);
                data.pressed_mouse_mask
                    .set(data.pressed_mouse_mask.get() & !MK_LBUTTON_MASK);
                data.events.borrow_mut().push(PlatformEvent::MouseInput {
                    state: ButtonState::Released,
                    button: MouseButton::Left,
                });
                // 仅在无其他鼠标键按住时释放捕获，避免多键拖拽提前丢失捕获。
                const MK_OTHER_BUTTONS: usize = MK_RBUTTON_MASK | MK_MBUTTON_MASK;
                if (wparam.0 & MK_OTHER_BUTTONS) == 0 && unsafe { GetCapture() } == hwnd {
                    data.releasing_capture.set(true);
                    let _ = unsafe { ReleaseCapture() };
                    data.releasing_capture.set(false);
                }
                LRESULT(0)
            }
            WM_RBUTTONDOWN => {
                refresh_modifiers(data);
                data.pressed_mouse_mask
                    .set(data.pressed_mouse_mask.get() | MK_RBUTTON_MASK);
                let _ = unsafe { SetCapture(hwnd) };
                data.events.borrow_mut().push(PlatformEvent::MouseInput {
                    state: ButtonState::Pressed,
                    button: MouseButton::Right,
                });
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                refresh_modifiers(data);
                data.pressed_mouse_mask
                    .set(data.pressed_mouse_mask.get() & !MK_RBUTTON_MASK);
                data.events.borrow_mut().push(PlatformEvent::MouseInput {
                    state: ButtonState::Released,
                    button: MouseButton::Right,
                });
                const MK_OTHER_BUTTONS: usize = MK_LBUTTON_MASK | MK_MBUTTON_MASK;
                if (wparam.0 & MK_OTHER_BUTTONS) == 0 && unsafe { GetCapture() } == hwnd {
                    data.releasing_capture.set(true);
                    let _ = unsafe { ReleaseCapture() };
                    data.releasing_capture.set(false);
                }
                LRESULT(0)
            }
            WM_MBUTTONDOWN => {
                refresh_modifiers(data);
                data.pressed_mouse_mask
                    .set(data.pressed_mouse_mask.get() | MK_MBUTTON_MASK);
                let _ = unsafe { SetCapture(hwnd) };
                data.events.borrow_mut().push(PlatformEvent::MouseInput {
                    state: ButtonState::Pressed,
                    button: MouseButton::Middle,
                });
                LRESULT(0)
            }
            WM_MBUTTONUP => {
                refresh_modifiers(data);
                data.pressed_mouse_mask
                    .set(data.pressed_mouse_mask.get() & !MK_MBUTTON_MASK);
                data.events.borrow_mut().push(PlatformEvent::MouseInput {
                    state: ButtonState::Released,
                    button: MouseButton::Middle,
                });
                const MK_OTHER_BUTTONS: usize = MK_LBUTTON_MASK | MK_RBUTTON_MASK;
                if (wparam.0 & MK_OTHER_BUTTONS) == 0 && unsafe { GetCapture() } == hwnd {
                    data.releasing_capture.set(true);
                    let _ = unsafe { ReleaseCapture() };
                    data.releasing_capture.set(false);
                }
                LRESULT(0)
            }
            WM_XBUTTONDOWN | WM_XBUTTONUP => {
                refresh_modifiers(data);
                let state = if msg == WM_XBUTTONDOWN {
                    ButtonState::Pressed
                } else {
                    ButtonState::Released
                };
                let xbutton = ((wparam.0 >> 16) & 0xFFFF) as u16;
                data.events.borrow_mut().push(PlatformEvent::MouseInput {
                    state,
                    button: MouseButton::from_win32_xbutton(xbutton),
                });
                LRESULT(1)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f64 / 120.0;
                data.events.borrow_mut().push(PlatformEvent::MouseWheel {
                    delta_x: 0.0,
                    delta_y: delta,
                });
                LRESULT(0)
            }
            WM_MOUSEHWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f64 / 120.0;
                data.events.borrow_mut().push(PlatformEvent::MouseWheel {
                    delta_x: delta,
                    delta_y: 0.0,
                });
                LRESULT(0)
            }
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                refresh_modifiers(data);
                let pressed = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
                let repeat = pressed && ((lparam.0 >> 30) & 1) != 0;
                let scan_code = ((lparam.0 >> 16) & 0xFF) as u32;
                let vk = (wparam.0 & 0xFFFF) as u16;
                let ime_attached = if vk == VK_PROCESSKEY.0 || (pressed && ime_trace_enabled()) {
                    let himc = unsafe { ImmGetContext(hwnd) };
                    let valid = !himc.is_invalid();
                    if valid {
                        let _ = unsafe { ImmReleaseContext(hwnd, himc) };
                    }
                    valid
                } else {
                    false
                };
                // 抬起事件或窗口未关联 IME 上下文时，VK_PROCESSKEY 按物理扫描码兜底还原。
                let recover_process_key = !pressed || !ime_attached;
                let key = translate_vk(vk, scan_code, recover_process_key);
                let physical_key = if vk == VK_PROCESSKEY.0 {
                    Some(translate_vk(vk, scan_code, true))
                } else {
                    Some(key.clone())
                };
                if pressed && ime_trace_enabled() {
                    // 输入法只在“焦点窗口 + 已关联输入上下文”时才投递 WM_IME_*，
                    // 这两个状态是排查组合事件缺失时最先要看的东西。
                    let focused = unsafe { GetFocus() } == hwnd;
                    ime_trace(format!(
                        "key down vk=0x{vk:02X} key={key:?} focus={focused} himc={ime_attached}"
                    ));
                }
                if pressed && vk == VK_PROCESSKEY.0 && !recover_process_key {
                    // VK_PROCESSKEY 说明这个按键已被输入法吞掉并用于组合；
                    // 若输入法只更新了自己的组合窗、没发 WM_IME_COMPOSITION，
                    // 这里主动拉一次，预编辑就不会丢。
                    sync_ime_preedit(data, hwnd);
                }
                data.events.borrow_mut().push(PlatformEvent::KeyInput {
                    state: if pressed {
                        ButtonState::Pressed
                    } else {
                        ButtonState::Released
                    },
                    key,
                    repeat,
                    scan_code,
                    physical_key,
                });
                // 吞掉 WM_SYSKEYUP(VK_MENU / VK_LMENU / VK_RMENU)，防止裸 Alt 激活系统菜单劫持焦点；
                // 无边框窗口按下 Alt+Space（lparam bit 29 置位表示 Alt 处于按下态）时显式转发
                // WM_SYSCOMMAND(SC_KEYMENU, VK_SPACE) 以唤起原生系统窗口菜单；
                // 其余系统键（如 Alt+F4 -> SC_CLOSE -> WM_CLOSE）继续交由 DefWindowProcW 处理。
                if msg == WM_SYSKEYUP && should_swallow_sys_key_up(vk) {
                    return LRESULT(0);
                }
                if msg == WM_SYSKEYDOWN
                    && vk == VK_SPACE.0
                    && !repeat
                    && (lparam.0 & (1 << 29)) != 0
                {
                    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
                    if (style & WS_SYSMENU.0) == 0 {
                        // 无边框窗口未设置 WS_SYSMENU，直接弹出动态构建的系统菜单。
                        crate::win32_window::show_system_menu_for_hwnd(hwnd, Some((0.0, 0.0)));
                    } else {
                        let _ = unsafe {
                            PostMessageW(
                                Some(hwnd),
                                WM_SYSCOMMAND,
                                WPARAM(SC_KEYMENU as usize),
                                LPARAM(VK_SPACE.0 as isize),
                            )
                        };
                    }
                    return LRESULT(0);
                }
                if msg == WM_SYSKEYDOWN || msg == WM_SYSKEYUP {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                LRESULT(0)
            }
            WM_SYSCOMMAND => {
                if should_swallow_sys_command(wparam.0)
                    && !is_alt_space_sys_command(wparam.0, lparam.0)
                {
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_CHAR | WM_SYSCHAR => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                // 无边框窗口（不含 WS_SYSMENU）按下 Alt+Space 后吞掉对应的 WM_SYSCHAR(VK_SPACE)
                // 以消除系统提示音；其余系统字符（如 Alt+F4）继续交由 DefWindowProcW 处理。
                if msg == WM_SYSCHAR {
                    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
                    if (style & WS_SYSMENU.0) == 0 && wparam.0 == usize::from(VK_SPACE.0) {
                        return LRESULT(0);
                    }
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                LRESULT(0)
            }
            WM_IME_SETCONTEXT => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                // 组合串最终由应用自己画进输入框，但“谁来画”这一步要等确认
                // 组合串真的能拿到之后再切换：先保持输入法自带组合窗，
                // 避免自绘还没生效时连输入法自己的提示也一起消失。
                ime_trace(format!(
                    "ime setcontext active={} lparam=0x{:X}",
                    wparam.0, lparam.0
                ));
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_IME_REQUEST => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                // 自绘组合串的应用必须回答“第 N 个字符在哪”，否则候选窗无法锚定到插入符，
                // 输入法会反复重问（表现为 WM_IME_REQUEST 高频循环）。
                // pt / rcDocument 都是屏幕坐标，而宿主上报的是客户区坐标。
                if wparam.0 == IMR_QUERYCHARPOSITION as usize {
                    if let Some((caret_x, caret_y, line_height)) =
                        crate::win32_window::win32::ime_caret_client()
                    {
                        let mut origin = POINT {
                            x: caret_x,
                            y: caret_y,
                        };
                        let mut top_left = POINT { x: 0, y: 0 };
                        let mut client = RECT::default();
                        unsafe {
                            let _ = ClientToScreen(hwnd, &mut origin);
                            let _ = ClientToScreen(hwnd, &mut top_left);
                            let _ = GetClientRect(hwnd, &mut client);
                        }
                        let info = unsafe { &mut *(lparam.0 as *mut IMECHARPOSITION) };
                        info.dwSize = core::mem::size_of::<IMECHARPOSITION>() as u32;
                        info.pt = origin;
                        info.cLineHeight = line_height;
                        info.rcDocument = RECT {
                            left: top_left.x,
                            top: top_left.y,
                            right: top_left.x + client.right,
                            bottom: top_left.y + client.bottom,
                        };
                        return LRESULT(1);
                    }
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_IME_STARTCOMPOSITION => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                if ime_trace_enabled() {
                    ime_trace(format!(
                        "ime start ime={:?} caret={:?}",
                        ime_description(),
                        crate::win32_window::win32::ime_caret_client()
                    ));
                }
                // 组合开始时输入法会重建自己的 UI，必须再报一次锚点。
                crate::win32_window::win32::reapply_ime_area(hwnd.0 as isize);
                data.events
                    .borrow_mut()
                    .push(PlatformEvent::Ime(ImeEvent::Enabled));
                sync_ime_preedit(data, hwnd);
                // 即便组合串由我们自绘，也必须走默认处理：默认 IME 窗口负责建立
                // 组合状态，之后 CUAS 才有“组合中”的镜像可镜像。
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_IME_NOTIFY => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                // 通知里最要紧的是“候选窗/组合窗变了”，说明组合串也刚更新过。
                // 有些输入法（Win11 微软拼音）只发通知不发 WM_IME_COMPOSITION，
                // 这里顺手拉一次组合状态，把漏掉的预编辑补回来。
                sync_ime_preedit(data, hwnd);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_IME_COMPOSITION => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                ime_trace(format!("ime composition flags=0x{:08X}", lparam.0));
                let himc = unsafe { ImmGetContext(hwnd) };
                if !himc.is_invalid() {
                    let flags = lparam.0 as u32;
                    if flags == 0 {
                        // 没有任何 GCS_ 标志表示本次组合被取消，必须清掉残留的预编辑。
                        mark_ime_preedit_delivered("");
                        data.events
                            .borrow_mut()
                            .push(PlatformEvent::Ime(ImeEvent::Preedit(String::new(), None)));
                    }
                    if (flags & GCS_RESULTSTR.0) != 0 {
                        if let Some(commit) = imm_string(himc, GCS_RESULTSTR) {
                            ime_trace(format!("ime result {commit:?}"));
                            // 这是全应用唯一的提交通道（ADR 0011）：每条
                            // WM_IME_COMPOSITION 携带的结果就是一次真实上屏，
                            // 不做任何去重——去重反而会吞掉连续输入的同词。
                            mark_ime_preedit_delivered("");
                            data.events
                                .borrow_mut()
                                .push(PlatformEvent::Ime(ImeEvent::Commit(commit)));
                        }
                    }
                    if (flags & GCS_COMPSTR.0) != 0 {
                        let preedit = imm_string(himc, GCS_COMPSTR).unwrap_or_default();
                        ime_trace(format!("ime preedit {preedit:?} flags=0x{flags:08X}"));
                        let cursor =
                            unsafe { ImmGetCompositionStringW(himc, GCS_CURSORPOS, None, 0) };
                        let sel = if cursor >= 0 {
                            let byte_pos = preedit
                                .char_indices()
                                .nth(cursor as usize)
                                .map_or(preedit.len(), |(idx, _)| idx);
                            Some((byte_pos, byte_pos))
                        } else {
                            None
                        };
                        mark_ime_preedit_delivered(&preedit);
                        data.events
                            .borrow_mut()
                            .push(PlatformEvent::Ime(ImeEvent::Preedit(preedit, sel)));
                    }
                    let _ = unsafe { ImmReleaseContext(hwnd, himc) };
                }
                // 关键：把消息继续交给默认 IME 窗口。它负责按 lParam 的标志更新
                // IMM32 组合状态；不交还的话，CUAS 的镜像永远停在空串，
                // 后续按键也就只剩“上屏结果”而没有“组合中”的中间态。
                let result = unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                // 组合串有可能是在默认 IME 窗口处理过程中才写进输入上下文的，
                // 所以处理完再补读一次；内容没变时会被预编辑去重挡掉。
                sync_ime_preedit(data, hwnd);
                result
            }
            WM_IME_ENDCOMPOSITION => {
                if crate::child_window_host::should_yield_parent_message_to_child(
                    is_child_focus_yielded(hwnd, data),
                    msg,
                ) {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                ime_trace("ime end");
                data.events
                    .borrow_mut()
                    .push(PlatformEvent::Ime(ImeEvent::Disabled));
                // 组合结束：清理残留预编辑（若已提交，提交串在上面已经补发过）。
                sync_ime_preedit(data, hwnd);
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_DROPFILES => {
                let hdrop = HDROP(wparam.0 as *mut c_void);
                let mut pt = POINT::default();
                let pos = if unsafe { DragQueryPoint(hdrop, &mut pt) }.as_bool() {
                    let scale = crate::win32_window::win32::scale_factor(hwnd.0 as isize);
                    Some(crate::drag_bridge::physical_client_to_logical(
                        pt.x, pt.y, scale,
                    ))
                } else {
                    None
                };
                let modifiers = current_modifiers();
                let count = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
                let mut dropped_paths = Vec::with_capacity(count as usize);
                for i in 0..count {
                    let len = unsafe { DragQueryFileW(hdrop, i, None) };
                    if len > 0 {
                        let mut buf = vec![0u16; (len + 1) as usize];
                        let copied = unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) };
                        if copied > 0 {
                            let path =
                                PathBuf::from(String::from_utf16_lossy(&buf[..copied as usize]));
                            dropped_paths.push(path);
                        }
                    }
                }
                unsafe { DragFinish(hdrop) };
                if !dropped_paths.is_empty() {
                    // 单轨入站拖放（UIPI 管理员降级路径）：仅推送唯一权威 InboundDragEvent，零双派发。
                    let is_from_temp_dir =
                        crate::drag_bridge::is_any_path_in_temp_dir(&dropped_paths);
                    let payload =
                        crate::drag_bridge::PlatformDragPayload::from_files(dropped_paths);
                    let ctx = crate::drag_bridge::ExternalDragContext {
                        allowed_effects: crate::drag_bridge::DropEffectMask::ALL,
                        preferred_effect: None,
                        modifiers,
                        is_right_drag: false,
                        is_virtual_files: false,
                        is_from_temp_dir,
                    };
                    let negotiated_effect = if let Some(negotiator) =
                        crate::drag_bridge::lookup_inbound_drop_negotiator(hwnd.0 as isize)
                    {
                        negotiator(pos, &ctx, &payload)
                    } else {
                        crate::drag_bridge::negotiate_drop_effect(
                            &ctx,
                            crate::drag_bridge::TargetDropCapabilities::default(),
                            crate::drag_bridge::ExternalDropPolicy::default(),
                        )
                    };
                    data.inbound_drag_events.borrow_mut().push(
                        crate::drag_bridge::InboundDragEvent {
                            phase: crate::drag_bridge::InboundDragPhase::Drop,
                            pos,
                            modifiers,
                            allowed_effects: ctx.allowed_effects,
                            preferred_effect: None,
                            is_right_drag: false,
                            negotiated_effect,
                            payload,
                            virtual_file_drop: None,
                            virtual_files_rejected_reason: None,
                        },
                    );
                    data.redraw_requested.store(true, Ordering::Release);
                }
                LRESULT(0)
            }
            WM_APP_WAKE => {
                data.redraw_requested.store(true, Ordering::Release);
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    struct WindowEntry {
        window: NativeWindow,
        state: PlatformState,
        a11y: Option<PlatformA11y>,
        deferred_integrations: super::DeferredWindowIntegrations,
        user_data: Rc<WindowUserData>,
        hwnd: HWND,
    }

    fn create_native_window(
        class_name: PCWSTR,
        hinstance: HINSTANCE,
        config: &WindowConfig,
    ) -> Result<WindowEntry, PlatformError> {
        let style = WINDOW_STYLE(compute_window_style(config));
        let (eff_min_w, eff_min_h) = config.effective_min_size();

        let sys_dpi = unsafe { GetDpiForSystem() };
        let init_scale = if sys_dpi == 0 {
            1.0
        } else {
            f64::from(sys_dpi) / 96.0
        };
        let init_logical_w = config.width.max(eff_min_w).max(1);
        let init_logical_h = config.height.max(eff_min_h).max(1);
        let init_phys_w = (f64::from(init_logical_w) * init_scale).round().max(1.0) as i32;
        let init_phys_h = (f64::from(init_logical_h) * init_scale).round().max(1.0) as i32;

        // 依据位置策略确定初始探测坐标点，使隐藏态窗口落在目标显示器上：
        // - 主屏幕左上角恒为 (0, 0)；
        // - CenterActiveMonitor 先采样当前鼠标指针屏幕坐标；
        // - 自定义坐标先落到对应坐标点所在显示器。
        let (seed_x, seed_y) = if let Some((x, y)) = config.initial_position {
            (x, y)
        } else {
            match config.position {
                WindowPosition::CenterPrimary => (0, 0),
                WindowPosition::CenterActiveMonitor => {
                    let mut cursor_pt = POINT::default();
                    if unsafe { GetCursorPos(&mut cursor_pt) }.is_ok() {
                        (cursor_pt.x, cursor_pt.y)
                    } else {
                        (0, 0)
                    }
                }
                WindowPosition::Physical { x, y } => (x, y),
                WindowPosition::Logical { x, y } => (
                    (f64::from(x) * init_scale).round() as i32,
                    (f64::from(y) * init_scale).round() as i32,
                ),
                WindowPosition::SystemDefault => {
                    if config.decorations {
                        (CW_USEDEFAULT, CW_USEDEFAULT)
                    } else {
                        (0, 0)
                    }
                }
            }
        };

        let title_wide: Vec<u16> = config
            .title
            .encode_utf16()
            .chain(core::iter::once(0))
            .collect();

        let redraw_requested = Arc::new(AtomicBool::new(true));
        let destroyed = Arc::new(AtomicBool::new(false));
        let cursor = Arc::new(AtomicU32::new(CursorIcon::Default.to_u32()));
        let click_through = Arc::new(AtomicBool::new(config.floating_policy.click_through));
        let fullscreen = Arc::new(AtomicBool::new(false));
        let resize_anchor = Arc::new(AtomicU8::new(crate::resize::ResizeAnchor::NONE.to_bits()));
        let composition_hook = crate::resize::new_shared_composition_hook();
        let use_no_redirection_bitmap = super::style_bits::should_use_no_redirection_bitmap(config);
        let (eff_max_w, eff_max_h) = config.effective_max_size();
        let geometry_control = Arc::new(std::sync::Mutex::new(
            crate::win32_window::Win32WindowGeometryControl::new(
                crate::win32_window::Win32WindowSizeConstraints::new(
                    eff_min_w, eff_min_h, eff_max_w, eff_max_h,
                ),
            ),
        ));
        let content_shield = Arc::new(std::sync::Mutex::new(
            crate::content_shield::WindowContentShieldControl::default(),
        ));
        let user_data = Rc::new(WindowUserData {
            decorations: config.decorations,
            resizable: config.resizable,
            is_popup: false,
            no_activate: should_suppress_mouse_activate(
                config.role,
                config.floating_policy.no_activate,
            ),
            geometry_control: Arc::clone(&geometry_control),
            content_shield: Arc::clone(&content_shield),
            frame_extra_w: std::cell::Cell::new(0),
            frame_extra_h: std::cell::Cell::new(0),
            cursor: Arc::clone(&cursor),
            click_through: Arc::clone(&click_through),
            fullscreen: Arc::clone(&fullscreen),
            resize_anchor: Arc::clone(&resize_anchor),
            composition_hook: Arc::clone(&composition_hook),
            tracking_leave: std::cell::Cell::new(false),
            minimized: std::cell::Cell::new(false),
            last_modifiers: std::cell::Cell::new(Modifiers::default()),
            last_system_dark: std::cell::Cell::new(crate::win32_frame::system_prefers_dark_mode()),
            last_system_transparency: std::cell::Cell::new(
                crate::win32_frame::system_prefers_transparency(),
            ),
            last_system_accent: std::cell::Cell::new(
                crate::system_accent::read_system_accent_srgb8(),
            ),
            last_high_contrast: std::cell::Cell::new(Some(is_system_high_contrast())),
            last_date_time_format: RefCell::new(Some(
                crate::system_date_time::system_date_time_format(),
            )),
            last_monitor: std::cell::Cell::new(0),
            is_ghost: config.role == crate::floating::WindowRole::Ghost,
            mouse_down_inside: std::cell::Cell::new(false),
            nc_mouse_down_or_sizemove: std::cell::Cell::new(false),
            pressed_mouse_mask: std::cell::Cell::new(0),
            releasing_capture: std::cell::Cell::new(false),
            child_focus_yielded: std::cell::Cell::new(false),
            clipboard_listener_registered: std::cell::Cell::new(false),
            session_notification_registered: std::cell::Cell::new(false),
            inbound_drop_reg: std::cell::Cell::new(None),
            inbound_drag_events: RefCell::new(Vec::new()),
            events: RefCell::new(Vec::new()),
            redraw_requested: Arc::clone(&redraw_requested),
            destroyed: Arc::clone(&destroyed),
        });

        let ex_style = WINDOW_EX_STYLE(super::style_bits::compute_window_ex_style(config));
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                class_name,
                PCWSTR(title_wide.as_ptr()),
                style,
                seed_x,
                seed_y,
                init_phys_w,
                init_phys_h,
                None,
                None,
                Some(hinstance),
                Some(Rc::as_ptr(&user_data).cast::<c_void>()),
            )
        }
        .map_err(|err| PlatformError::Window(format!("CreateWindowExW failed: {err}")))?;

        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&user_data) as isize);
        }
        if (ex_style & WS_EX_LAYERED) != WINDOW_EX_STYLE(0) {
            // SAFETY: `hwnd` 为刚通过 `CreateWindowExW` 创建的有效顶层窗口句柄；带 `WS_EX_LAYERED`
            // 建窗时必须显式初始化 `alpha = 255`，避免首帧因分层属性未初始化而不可见。
            unsafe {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            }
        }
        // 非幽灵顶层窗口注册系统剪贴板格式监听器，在外部修改剪贴板时即时派发 ClipboardChanged。
        if !user_data.is_ghost && unsafe { AddClipboardFormatListener(hwnd) }.is_ok() {
            user_data.clipboard_listener_registered.set(true);
        }
        // 非幽灵顶层窗口注册会话变更通知，捕获锁屏/解锁/会话断开；注册失败不阻塞窗口创建。
        if !user_data.is_ghost
            && unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }.is_ok()
        {
            user_data.session_notification_registered.set(true);
        }
        let accept_file_drops = should_accept_file_drops(config.role);
        let defer_integrations = super::should_defer_post_present_integrations(config);
        // 幽灵覆盖窗不作为跨程序拖放目标；隐藏态延迟显窗则将 OLE Drop 推迟至首帧呈现后挂载。
        if accept_file_drops && !defer_integrations {
            let elevation = crate::drag_bridge::current_process_elevation();
            let reg = crate::drag_bridge::install_inbound_drop_bridge(
                hwnd.0 as isize,
                elevation,
                WindowDropSink {
                    hwnd: hwnd.0 as isize,
                    user_data: Rc::downgrade(&user_data),
                },
            );
            user_data.inbound_drop_reg.set(Some(reg));
        }

        let has_backdrop = config
            .backdrop
            .is_some_and(|material| material != crate::win32_frame::WindowBackdropMaterial::None);
        if !config.decorations {
            // 按每窗配置应用无边框 DWM 圆角偏好与 1px 顶边阴影开关，并记录供子类化与 DWM 重组复用。
            crate::win32_frame::apply_borderless_dwm_with_config(
                hwnd.0 as isize,
                crate::win32_frame::BorderlessDwmConfig {
                    corner_preference: config.corner_preference,
                    borderless_shadow: config.borderless_shadow,
                },
                has_backdrop,
            );
        } else if config.corner_preference != crate::window::WindowCornerPreference::Default {
            let _ = crate::win32_frame::set_window_corner_preference(
                hwnd.0 as isize,
                config.corner_preference,
            );
        }

        let initial_dark = crate::win32_frame::system_prefers_dark_mode().unwrap_or(false);
        if let Some(icon) = config.resolved_window_icon(initial_dark) {
            let _ = crate::win32_frame::set_window_icon(hwnd.0 as isize, icon);
        }

        // 在窗口显示前，查询目标显示器的真实工作区（扣除任务栏）与真实 DPI 缩放因子，
        // 计算精确的居中或自定义坐标以及物理宽高并一次性应用。
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let mut mi = MONITORINFO {
            cbSize: core::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor_scale = crate::win32_window::win32::scale_factor(hwnd.0 as isize);
        let work_area = if unsafe { GetMonitorInfoW(monitor, &mut mi) }.as_bool() {
            (
                mi.rcWork.left,
                mi.rcWork.top,
                mi.rcWork.right,
                mi.rcWork.bottom,
            )
        } else {
            (
                0,
                0,
                (1920.0 * monitor_scale).round() as i32,
                (1080.0 * monitor_scale).round() as i32,
            )
        };

        // 对带原生装饰的窗口，测算外框相对于客户区的非客户区边框差值，保证客户区物理尺寸严格等于请求值。
        let (extra_w, extra_h) = if config.decorations {
            let mut client_rc = RECT::default();
            if unsafe { GetClientRect(hwnd, &mut client_rc) }.is_ok() {
                let cw = (client_rc.right - client_rc.left).max(1);
                let ch = (client_rc.bottom - client_rc.top).max(1);
                ((init_phys_w - cw).max(0), (init_phys_h - ch).max(0))
            } else {
                (0, 0)
            }
        } else {
            (0, 0)
        };
        user_data.frame_extra_w.set(extra_w);
        user_data.frame_extra_h.set(extra_h);

        let placement = resolve_window_placement(config, work_area, monitor_scale);
        let outer_w = placement.width + extra_w;
        let outer_h = placement.height + extra_h;
        let (final_x, final_y) = if let Some((x, y)) = config.initial_position {
            (x, y)
        } else {
            match config.position {
                WindowPosition::CenterPrimary | WindowPosition::CenterActiveMonitor => {
                    let work_w = (work_area.2 - work_area.0).max(1);
                    let work_h = (work_area.3 - work_area.1).max(1);
                    (
                        work_area.0 + ((work_w - outer_w) / 2).max(0),
                        work_area.1 + ((work_h - outer_h) / 2).max(0),
                    )
                }
                _ => (placement.x, placement.y),
            }
        };

        if config.initial_position.is_some()
            || !(config.decorations && matches!(config.position, WindowPosition::SystemDefault))
        {
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    final_x,
                    final_y,
                    outer_w,
                    outer_h,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        } else if outer_w != init_phys_w || outer_h != init_phys_h {
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    outer_w,
                    outer_h,
                    ::windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                        | SWP_NOZORDER
                        | SWP_NOACTIVATE
                        | SWP_FRAMECHANGED,
                );
            }
        }

        // 清空隐藏定位阶段产生的中间尺寸消息，使应用在 resumed 时直接读取最终稳定尺寸。
        user_data.events.borrow_mut().clear();

        let window = NativeWindow::from_win32(
            Window::new(
                hwnd.0 as isize,
                hinstance.0 as isize,
                config.decorations,
                cursor,
                click_through,
                fullscreen,
                geometry_control,
                redraw_requested,
                destroyed,
            )
            .with_content_shield(content_shield)
            .with_resize_anchor(resize_anchor)
            .with_no_redirection_bitmap(use_no_redirection_bitmap)
            .with_composition_hook(composition_hook),
        );
        // AccessKit SubclassingAdapter 必须在 ShowWindow 之前完成窗口子类化（否则 IsWindowVisible
        // 为真会导致 WM_GETOBJECT 永久失效），且其惰性激活在辅助技术接入前几乎零开销，故不纳入延迟列表。
        let a11y = super::should_attach_win32_a11y_before_show(config)
            .then(|| PlatformA11y::for_win32(hwnd.0 as isize));
        let show_no_activate = should_show_no_activate(config);
        if config.visible {
            if !show_no_activate && config.initial_maximized {
                let normal_bounds = config.initial_normal_bounds.or_else(|| {
                    let mut rc = RECT::default();
                    if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok()
                        && rc.right > rc.left
                        && rc.bottom > rc.top
                    {
                        Some(crate::ScreenRect::new(
                            rc.left,
                            rc.top,
                            (rc.right - rc.left) as u32,
                            (rc.bottom - rc.top) as u32,
                        ))
                    } else {
                        None
                    }
                });
                if let Some(nb) = normal_bounds {
                    window.set_normal_bounds(nb);
                }
                window.set_maximized_with_bounds(true, normal_bounds);
            } else {
                let show_cmd = if show_no_activate {
                    SW_SHOWNOACTIVATE
                } else {
                    SW_SHOW
                };
                unsafe {
                    let _ = ShowWindow(hwnd, show_cmd);
                }
            }
        } else if !show_no_activate && config.initial_maximized {
            // 隐藏创建的初始最大化窗口（如启动画面延迟显窗）在首帧渲染前预置为目标显示器工作区尺寸，
            // 同时缓存常规外框供后续取消最大化还原，避免首帧启动画面仍按非最大化尺寸渲染。
            let current_outer = {
                let mut rc = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok()
                    && rc.right > rc.left
                    && rc.bottom > rc.top
                {
                    Some(crate::ScreenRect::new(
                        rc.left,
                        rc.top,
                        (rc.right - rc.left) as u32,
                        (rc.bottom - rc.top) as u32,
                    ))
                } else {
                    None
                }
            };
            let target_monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
            let mut target_mi = MONITORINFO {
                cbSize: core::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let target_work_area =
                if unsafe { GetMonitorInfoW(target_monitor, &mut target_mi) }.as_bool() {
                    (
                        target_mi.rcWork.left,
                        target_mi.rcWork.top,
                        target_mi.rcWork.right,
                        target_mi.rcWork.bottom,
                    )
                } else {
                    work_area
                };
            let (preserved_normal, work_rect) = resolve_deferred_maximized_bounds(
                config.initial_normal_bounds,
                current_outer,
                target_work_area,
            );
            if let Some(nb) = preserved_normal {
                window.set_normal_bounds(nb);
            }
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    work_rect.x,
                    work_rect.y,
                    work_rect.width as i32,
                    work_rect.height as i32,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
            user_data.events.borrow_mut().clear();
        }
        let size = window.inner_size();
        let mut state = PlatformState::new(
            config,
            Extent::new(size.width, size.height),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state.scale_factor = window.scale_factor();
        state.visible = window.is_visible().unwrap_or(true);
        if show_no_activate {
            state.focused = false;
        }

        Ok(WindowEntry {
            window,
            state,
            a11y,
            deferred_integrations: super::DeferredWindowIntegrations::new(
                accept_file_drops,
                defer_integrations,
            ),
            user_data,
            hwnd,
        })
    }

    /// 查询指定屏幕矩形所在显示器的工作区并按配置执行越界裁剪。
    fn resolve_popup_rect(
        config: &crate::popup_host::PopupWindowConfig,
    ) -> crate::window::ScreenRect {
        if !config.clamp_to_work_area {
            return config.screen_rect;
        }
        let anchor = POINT {
            x: config.screen_rect.x,
            y: config.screen_rect.y,
        };
        let monitor = unsafe { MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST) };
        let mut mi = MONITORINFO {
            cbSize: core::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut mi) }.as_bool() {
            let work_area = crate::window::ScreenRect::new(
                mi.rcWork.left,
                mi.rcWork.top,
                (mi.rcWork.right - mi.rcWork.left).max(0) as u32,
                (mi.rcWork.bottom - mi.rcWork.top).max(0) as u32,
            );
            crate::popup_host::clamp_popup_to_work_area(config.screen_rect, work_area)
        } else {
            config.screen_rect
        }
    }

    /// 创建无边框、无激活（`WS_POPUP | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`）的原生弹出窗。
    fn create_native_popup_window(
        class_name: PCWSTR,
        hinstance: HINSTANCE,
        owner_hwnd: Option<HWND>,
        popup_id: u64,
        config: &crate::popup_host::PopupWindowConfig,
    ) -> Result<WindowEntry, PlatformError> {
        let rect = resolve_popup_rect(config);
        let width = rect.width.max(1) as i32;
        let height = rect.height.max(1) as i32;

        let redraw_requested = Arc::new(AtomicBool::new(true));
        let destroyed = Arc::new(AtomicBool::new(false));
        let cursor = Arc::new(AtomicU32::new(CursorIcon::Default.to_u32()));
        let click_through = Arc::new(AtomicBool::new(false));
        let fullscreen = Arc::new(AtomicBool::new(false));
        let resize_anchor = Arc::new(AtomicU8::new(crate::resize::ResizeAnchor::NONE.to_bits()));
        let geometry_control = Arc::new(std::sync::Mutex::new(
            crate::win32_window::Win32WindowGeometryControl::default(),
        ));
        let content_shield = Arc::new(std::sync::Mutex::new(
            crate::content_shield::WindowContentShieldControl::default(),
        ));
        let user_data = Rc::new(WindowUserData {
            decorations: false,
            resizable: false,
            is_popup: true,
            no_activate: true,
            geometry_control: Arc::clone(&geometry_control),
            content_shield: Arc::clone(&content_shield),
            frame_extra_w: std::cell::Cell::new(0),
            frame_extra_h: std::cell::Cell::new(0),
            cursor: Arc::clone(&cursor),
            click_through: Arc::clone(&click_through),
            fullscreen: Arc::clone(&fullscreen),
            resize_anchor: Arc::clone(&resize_anchor),
            composition_hook: crate::resize::new_shared_composition_hook(),
            tracking_leave: std::cell::Cell::new(false),
            minimized: std::cell::Cell::new(false),
            last_modifiers: std::cell::Cell::new(Modifiers::default()),
            last_system_dark: std::cell::Cell::new(crate::win32_frame::system_prefers_dark_mode()),
            last_system_transparency: std::cell::Cell::new(
                crate::win32_frame::system_prefers_transparency(),
            ),
            last_system_accent: std::cell::Cell::new(
                crate::system_accent::read_system_accent_srgb8(),
            ),
            last_high_contrast: std::cell::Cell::new(Some(is_system_high_contrast())),
            last_date_time_format: RefCell::new(Some(
                crate::system_date_time::system_date_time_format(),
            )),
            last_monitor: std::cell::Cell::new(0),
            is_ghost: true,
            mouse_down_inside: std::cell::Cell::new(false),
            nc_mouse_down_or_sizemove: std::cell::Cell::new(false),
            pressed_mouse_mask: std::cell::Cell::new(0),
            releasing_capture: std::cell::Cell::new(false),
            child_focus_yielded: std::cell::Cell::new(false),
            clipboard_listener_registered: std::cell::Cell::new(false),
            session_notification_registered: std::cell::Cell::new(false),
            inbound_drop_reg: std::cell::Cell::new(None),
            inbound_drag_events: RefCell::new(Vec::new()),
            events: RefCell::new(Vec::new()),
            redraw_requested: Arc::clone(&redraw_requested),
            destroyed: Arc::clone(&destroyed),
        });

        let style = WINDOW_STYLE(config.win32_style_bits());
        let ex_style = WINDOW_EX_STYLE(config.win32_ex_style_bits());
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                class_name,
                w!(""),
                style,
                rect.x,
                rect.y,
                width,
                height,
                owner_hwnd,
                None,
                Some(hinstance),
                Some(Rc::as_ptr(&user_data).cast::<c_void>()),
            )
        }
        .map_err(|err| PlatformError::Window(format!("CreateWindowExW popup failed: {err}")))?;

        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&user_data) as isize);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }

        user_data.events.borrow_mut().clear();

        let window = NativeWindow::from_win32(
            Window::new(
                hwnd.0 as isize,
                hinstance.0 as isize,
                false,
                cursor,
                click_through,
                fullscreen,
                geometry_control,
                redraw_requested,
                destroyed,
            )
            .with_popup_id(popup_id)
            .with_content_shield(content_shield)
            .with_resize_anchor(resize_anchor),
        );
        // 轻量原生弹出窗的语义已由宿主树 `overlay.a11y` 统一承载，且主循环不泵弹出窗无障碍，
        // 此处不单独挂载 Win32 UIA，避免在 `ShowWindow` 之后误触发 `UiaProvider::new skipped` 告警。
        let a11y = None;
        let popup_win_cfg = WindowConfig {
            title: String::new(),
            width: rect.width.max(1),
            height: rect.height.max(1),
            resizable: false,
            decorations: false,
            min_width: 1,
            min_height: 1,
            visible: true,
            ..WindowConfig::default()
        };
        let mut state = PlatformState::new(
            &popup_win_cfg,
            Extent::new(rect.width.max(1), rect.height.max(1)),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state.scale_factor = window.scale_factor();
        state.visible = true;
        state.focused = false;

        Ok(WindowEntry {
            window,
            state,
            a11y,
            deferred_integrations: super::DeferredWindowIntegrations::new(false, false),
            user_data,
            hwnd,
        })
    }

    /// 重定位已有的原生弹出窗并保持无激活语义。
    fn reposition_native_popup_window(hwnd: HWND, config: &crate::popup_host::PopupWindowConfig) {
        let rect = resolve_popup_rect(config);
        let insert_after = if config.topmost {
            Some(HWND_TOPMOST)
        } else {
            None
        };
        let flags = if config.topmost {
            SWP_NOACTIVATE
        } else {
            SWP_NOACTIVATE | SWP_NOZORDER
        };
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                insert_after,
                rect.x,
                rect.y,
                rect.width.max(1) as i32,
                rect.height.max(1) as i32,
                flags,
            );
        }
    }

    /// UI 线程的 COM/OLE 作用域。
    ///
    /// 可选地在本线程初始化 OLE/COM。
    ///
    /// TSF（文本服务框架）以单线程套间（STA）为前提。
    ///
    /// 这是 Windows 输入法链路里最容易被忽略的一条硬性要求：TSF 的线程管理器、
    /// CUAS 兼容层（负责把 TSF 输入法的组合串翻译成 IMM32 的 `WM_IME_*` 消息）
    /// 都必须在 STA 线程上激活。线程未经 `OleInitialize` / `CoInitializeEx(APT)`
    /// 初始化 COM 时，`msctf.dll` 虽然已被 `user32` 加载进进程，却无法真正接管输入：
    ///
    /// * 按键仍会被输入法吞掉，应用只看到 `WM_KEYDOWN` + `VK_PROCESSKEY`；
    /// * 组合串被输入法画在它自己的窗口里（所以能看到候选框和拼音）；
    /// * `TranslateMessage` 无法生成 `WM_IME_STARTCOMPOSITION` / `WM_IME_COMPOSITION`；
    /// * `ImmGetCompositionString(GCS_COMPSTR)` 永远返回空；
    /// * 输入法还会反复用 `IMR_QUERYCHARPOSITION` 询问插入符位置（因为它想内联绘制）。
    ///
    /// 本窗口是 TSF-unaware 的 IMM32 应用，正确做法是：只做 COM STA 初始化，
    /// **不要**自己创建 `ITfThreadMgr`（那会把进程标记为 TSF-aware，反而关闭 CUAS
    /// 兼容层，此后必须自己实现 `ITextStoreACP` 才有输入）。初始化后 CUAS 会把
    /// TSF 输入法的组合过程翻译成标准的 `WM_IME_*` 消息，正好对应 ADR 0011
    /// “组合串即缓冲区文本”的设计。
    ///
    /// 成功初始化后必须配对反初始化，否则退出时可能残留 COM 引用。
    struct OleScope {
        initialized: bool,
    }

    impl OleScope {
        fn enter() -> Self {
            // SAFETY: 必须在创建窗口、泵消息的同一线程、且在输入法首次激活之前调用。
            let result = unsafe { OleInitialize(None) };
            let initialized = result.is_ok();
            // 启动早期初始化 COM Low Mandatory Label（S:(ML;;NW;;;LW)），
            // 解决高权限管理员进程向普通权限外部程序外拖时回调 IDataObject 触发 RPC_E_ACCESS_DENIED。
            let _ = crate::ole_drag::init_com_low_mandatory_security();
            let code = result.as_ref().err().map_or(0, |err| err.code().0);
            ime_trace(format!(
                "OleInitialize hr=0x{code:08X} ok={initialized} (0x80010106=thread already STA)"
            ));
            Self { initialized }
        }
    }

    impl Drop for OleScope {
        fn drop(&mut self) {
            // 优雅退出时刷新 OLE 剪贴板，使进程退出后外部仍可粘贴已复制的静态格式。
            let _ = crate::clipboard::SystemClipboard::flush_clipboard();
            if self.initialized {
                unsafe { OleUninitialize() };
            }
        }
    }

    pub(super) fn run_event_loop<A: PlatformApp>(
        config: WindowConfig,
        mut app: A,
    ) -> Result<(), PlatformError> {
        // 必须在注册窗口类与创建窗口之前完成 STA 初始化：
        // 输入法会在窗口首次激活时就接管该线程的输入。
        let _ole = OleScope::enter();
        let hmodule = unsafe { GetModuleHandleW(None) }
            .map_err(|err| PlatformError::EventLoop(format!("GetModuleHandleW failed: {err}")))?;
        let hinstance = HINSTANCE(hmodule.0);
        let class_name = w!("UnboundUiWindowClass");
        let ghost_class_name = w!("UnboundUiGhostClass");
        let default_cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();

        // 不设置 `CS_OWNDC`（确保运行时可无障碍切换 `WS_EX_LAYERED`），且移除 `CS_HREDRAW | CS_VREDRAW`
        // 以避免缩放期间触发整窗无效化重绘；幽灵窗保留原样式。
        let wc = WNDCLASSEXW {
            cbSize: core::mem::size_of::<WNDCLASSEXW>() as u32,
            style: Default::default(),
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: Default::default(),
            hCursor: default_cursor,
            hbrBackground: Default::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: class_name,
            hIconSm: Default::default(),
        };
        unsafe { RegisterClassExW(&wc) };

        // Register an independent ghost/layered window class without `CS_OWNDC`
        // because Win32 forbids combining `WS_EX_LAYERED` with `CS_OWNDC`/`CS_CLASSDC`.
        let ghost_wc = WNDCLASSEXW {
            cbSize: core::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: Default::default(),
            hCursor: default_cursor,
            hbrBackground: Default::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: ghost_class_name,
            hIconSm: Default::default(),
        };
        unsafe { RegisterClassExW(&ghost_wc) };

        let primary_class = if super::style_bits::should_use_layered_ghost_class(
            config.role,
            config.floating_policy,
        ) {
            ghost_class_name
        } else {
            class_name
        };
        let primary_entry = create_native_window(primary_class, hinstance, &config)?;
        let mut primary_id = primary_entry.window.id();
        let primary_hwnd_atomic = Arc::new(AtomicIsize::new(primary_entry.window.raw_win32_hwnd()));
        let wake_pending = Arc::new(AtomicBool::new(false));

        let wake_target = Arc::clone(&primary_hwnd_atomic);
        let wake_flag = Arc::clone(&wake_pending);
        let waker: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            wake_flag.store(true, Ordering::Release);
            let hwnd = wake_target.load(Ordering::Acquire);
            if hwnd != 0 {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(hwnd as *mut c_void)),
                        WM_APP_WAKE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        });

        let mut windows = vec![primary_entry];
        let mut popup_registry = crate::popup_host::PopupHostRegistry::new();
        let mut popup_windows: Vec<(u64, WindowEntry)> = Vec::new();
        app.attach_waker(waker);
        let first = &mut windows[0];
        app.resumed(&mut first.state, &first.window);

        let mut msg = MSG::default();
        let high_res_timer = HighResWaitableTimer::try_create();
        let high_res_available = high_res_timer.is_some();
        for entry in &mut windows {
            entry
                .state
                .pacer
                .set_high_res_timer_available(high_res_available);
            if let Some(hz) = entry.window.refresh_rate_hz() {
                entry.state.pacer.set_display_refresh_hz(hz);
            }
        }
        let mut last_occlusion_probe = Instant::now();
        const OCCLUSION_PROBE_INTERVAL: Duration =
            crate::overlay_host::DEFAULT_OCCLUSION_POLL_INTERVAL;
        let elevated_drop_fallback = crate::drag_bridge::select_inbound_drop_strategy(
            crate::drag_bridge::current_process_elevation(),
        )
            == crate::drag_bridge::InboundDropStrategy::ElevatedWmDropFilesFallback;
        let mut elevated_hover_poller = crate::drag_bridge::ElevatedDropHoverPoller::new();

        'main_loop: while !windows.is_empty() {
            // 每轮主循环顶部刷新 EventDispatch 心跳，确保连续重绘/动画走 continue 分支时仍按帧推进时间戳。
            MainLoopHeartbeat::global().set_phase(MainLoopPhase::EventDispatch);
            let mut modal_exit = false;
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                if msg.message == WM_QUIT {
                    break 'main_loop;
                }
                unsafe {
                    let _ = TranslateMessage(&msg);
                }
                {
                    let mut modal_step = |target_hwnd: HWND| {
                        if modal_exit {
                            return;
                        }
                        let Some(entry) = windows.iter_mut().find(|e| e.hwnd == target_hwnd) else {
                            return;
                        };
                        let pending: Vec<PlatformEvent> =
                            entry.user_data.events.borrow_mut().drain(..).collect();
                        if pending.is_empty() {
                            return;
                        }
                        let now = Instant::now();
                        let active_anchor = crate::resize::ResizeAnchor::from_bits(
                            entry.user_data.resize_anchor.load(Ordering::Acquire),
                        );
                        entry.state.set_resize_anchor(active_anchor);
                        entry
                            .state
                            .set_modal_resize_active(active_anchor.is_active());
                        entry
                            .state
                            .set_pointer_captured(entry.window.has_mouse_capture());
                        for platform_event in pending {
                            if matches!(platform_event, PlatformEvent::CloseRequested) {
                                entry.user_data.events.borrow_mut().push(platform_event);
                                return;
                            }
                            for out in apply(&mut entry.state, &platform_event, now) {
                                if app.event(&mut entry.state, &entry.window, out) == Flow::Exit {
                                    modal_exit = true;
                                    return;
                                }
                            }
                        }
                        entry.state.pacer.request_immediate(now);
                        if app.frame(&mut entry.state, &entry.window) == Flow::Exit {
                            modal_exit = true;
                        }
                        // 模态拖拽缩放期间跳过高频同步无障碍树更新；退出模态拖拽（`WM_EXITSIZEMOVE`）后
                        // 主循环会统一执行一次 `pump_a11y` 同步最终几何信息。
                    };
                    let _guard = ModalDispatchGuard::install(&mut modal_step);
                    unsafe {
                        DispatchMessageW(&msg);
                    }
                }
                crate::crash_guard::propagate_pending_ffi_panic();
                if modal_exit {
                    break 'main_loop;
                }
            }

            for entry in &mut windows {
                let active_anchor = crate::resize::ResizeAnchor::from_bits(
                    entry.user_data.resize_anchor.load(Ordering::Acquire),
                );
                entry.state.set_resize_anchor(active_anchor);
                entry
                    .state
                    .set_modal_resize_active(active_anchor.is_active());
                let events: Vec<PlatformEvent> =
                    entry.user_data.events.borrow_mut().drain(..).collect();

                for platform_event in events {
                    let now = Instant::now();
                    if matches!(platform_event, PlatformEvent::CloseRequested) {
                        // 先将原生关窗请求转发给应用层决定拦截或放行；
                        // 仅当应用返回 `Flow::Exit` 或通过 `take_window_close_requests` 显式下发关闭时才销毁窗口。
                        let flow = app.event(&mut entry.state, &entry.window, platform_event);
                        if flow == Flow::Exit {
                            break 'main_loop;
                        }
                        break;
                    }

                    if matches!(platform_event, PlatformEvent::FileDrop(_)) {
                        elevated_hover_poller.clear_on_drop();
                    }
                    if matches!(
                        platform_event,
                        PlatformEvent::MonitorChanged { .. }
                            | PlatformEvent::DisplayTopologyChanged
                    ) {
                        if let Some(hz) = entry.window.refresh_rate_hz() {
                            entry.state.pacer.set_display_refresh_hz(hz);
                        }
                    }
                    entry
                        .state
                        .set_pointer_captured(entry.window.has_mouse_capture());
                    for out in apply(&mut entry.state, &platform_event, now) {
                        if app.event(&mut entry.state, &entry.window, out) == Flow::Exit {
                            break 'main_loop;
                        }
                    }
                }

                let inbound_events: Vec<crate::drag_bridge::InboundDragEvent> = entry
                    .user_data
                    .inbound_drag_events
                    .borrow_mut()
                    .drain(..)
                    .collect();
                for event in inbound_events {
                    if event.is_drop() {
                        elevated_hover_poller.clear_on_drop();
                    }
                    app.on_inbound_drag_payload(&entry.window, &event);
                }
            }

            // 当宿主窗口最小化或隐藏时，级联关闭其名下所有原生弹出窗并发出 PopupDismissed。
            for entry in &mut windows {
                if entry.state.minimized || !entry.state.visible {
                    let owner_id = crate::windows::WindowId(entry.window.raw_win32_hwnd() as u64);
                    let dismissed = popup_registry.close_for_owner(owner_id);
                    for action in dismissed {
                        if let crate::popup_host::PopupSyncAction::Close { id, .. } = action {
                            if let Some(pos) = popup_windows.iter().position(|(pid, _)| *pid == id)
                            {
                                let (_, popup_entry) = popup_windows.remove(pos);
                                app.window_closing(&popup_entry.window);
                                if !popup_entry.window.is_destroyed() {
                                    let _ = unsafe { DestroyWindow(popup_entry.hwnd) };
                                }
                            }
                            let now = Instant::now();
                            for out in
                                apply(&mut entry.state, &PlatformEvent::PopupDismissed { id }, now)
                            {
                                if app.event(&mut entry.state, &entry.window, out) == Flow::Exit {
                                    break 'main_loop;
                                }
                            }
                        }
                    }
                }
            }

            // 派发所有原生弹出窗收到的指针/滚轮等平台事件。
            for (_, popup_entry) in &mut popup_windows {
                let events: Vec<PlatformEvent> = popup_entry
                    .user_data
                    .events
                    .borrow_mut()
                    .drain(..)
                    .collect();
                for platform_event in events {
                    let now = Instant::now();
                    for out in apply(&mut popup_entry.state, &platform_event, now) {
                        if app.event(&mut popup_entry.state, &popup_entry.window, out) == Flow::Exit
                        {
                            break 'main_loop;
                        }
                    }
                }
            }

            if windows.is_empty() {
                break;
            }

            let probe_now = Instant::now();
            if elevated_drop_fallback {
                let any_mouse_down_inside = windows.iter().any(|e| {
                    e.user_data.mouse_down_inside.get()
                        || e.user_data.nc_mouse_down_or_sizemove.get()
                });
                let gate = crate::drag_bridge::ElevatedHoverPollGate {
                    mouse_down_inside: any_mouse_down_inside,
                    internal_drag_active: app.is_internal_drag_active(),
                };
                let (left_button_down, cursor_over_app_window, cursor_screen) =
                    if gate.allows_poll() {
                        let excluded: Vec<isize> = windows
                            .iter()
                            .filter(|e| e.user_data.is_ghost)
                            .map(|e| e.hwnd.0 as isize)
                            .chain(popup_windows.iter().map(|(_, p)| p.hwnd.0 as isize))
                            .collect();
                        let targets: Vec<isize> = windows
                            .iter()
                            .filter(|e| !e.user_data.is_ghost)
                            .map(|e| e.hwnd.0 as isize)
                            .collect();
                        let filter = crate::z_order::ZOrderProbeFilter::for_current_process()
                            .with_excluded_hwnds(excluded)
                            .with_app_target_hwnds(targets);
                        crate::drag_bridge::sample_elevated_drag_hover(&filter)
                    } else {
                        (false, None, (0, 0))
                    };
                let transition =
                    elevated_hover_poller.step(crate::drag_bridge::ElevatedHoverSample {
                        now: probe_now,
                        gate,
                        left_button_down,
                        cursor_over_app_window,
                        cursor_screen,
                    });
                match transition {
                    crate::drag_bridge::ElevatedHoverTransition::HoverEntered {
                        target_hwnd,
                        cursor_screen,
                    }
                    | crate::drag_bridge::ElevatedHoverTransition::HoverMoved {
                        target_hwnd,
                        cursor_screen,
                    } => {
                        if let Some(entry) =
                            windows.iter().find(|e| e.hwnd.0 as isize == target_hwnd)
                        {
                            app.on_elevated_drag_hover(&entry.window, true, cursor_screen);
                        }
                    }
                    crate::drag_bridge::ElevatedHoverTransition::HoverLeft { previous_hwnd } => {
                        if let Some(entry) =
                            windows.iter().find(|e| e.hwnd.0 as isize == previous_hwnd)
                        {
                            app.on_elevated_drag_hover(&entry.window, false, cursor_screen);
                        }
                    }
                    crate::drag_bridge::ElevatedHoverTransition::None => {}
                }
            }
            if probe_now.saturating_duration_since(last_occlusion_probe) >= OCCLUSION_PROBE_INTERVAL
            {
                last_occlusion_probe = probe_now;
                for entry in &mut windows {
                    let occluded = probe_window_occluded(entry.hwnd);
                    if occluded != entry.state.occluded {
                        for out in apply(
                            &mut entry.state,
                            &PlatformEvent::Occluded(occluded),
                            probe_now,
                        ) {
                            if app.event(&mut entry.state, &entry.window, out) == Flow::Exit {
                                break 'main_loop;
                            }
                        }
                    }
                }
            }

            let woke = wake_pending.swap(false, Ordering::AcqRel);
            if woke {
                // 后台线程通过 waker 唤醒事件循环后，以语义化 `request_frame` 标记可见未挂起窗口有待绘帧，
                // 受 `FramePacer::should_render` 门控（空闲态首帧仍保持零延迟出帧）。
                let wake_now = Instant::now();
                for entry in &mut windows {
                    if !entry.state.pacer.is_suspended() {
                        entry.state.pacer.request_frame(wake_now);
                    }
                }
            }

            MainLoopHeartbeat::global().set_phase(MainLoopPhase::Rendering);
            let frame_now = Instant::now();
            let app_wake_due = app.next_wake().is_some_and(|t| t <= frame_now);
            for entry in &mut windows {
                if entry.state.pacer.is_suspended() {
                    // 0-FPS 挂起态收到跨线程唤醒（如托盘事件）时执行一次无提交驱动，供应用排空事件或恢复窗口。
                    if woke && app.frame(&mut entry.state, &entry.window) == Flow::Exit {
                        break 'main_loop;
                    }
                    continue;
                }
                let redraw = entry
                    .user_data
                    .redraw_requested
                    .swap(false, Ordering::AcqRel);
                let mut should_render = crate::pacing::evaluate_window_render_gate(
                    &mut entry.state.pacer,
                    redraw,
                    app_wake_due,
                    frame_now,
                );
                if !should_render && entry.state.pacer.within_spin_lead(frame_now) {
                    let hit = entry.state.pacer.spin_to_deadline();
                    should_render = entry.state.pacer.should_render(hit);
                }
                if !should_render {
                    continue;
                }
                entry.state.pacer.clear_pending_frame();
                if app.frame(&mut entry.state, &entry.window) == Flow::Exit {
                    break 'main_loop;
                }
                // 首帧呈现并显窗后，再挂载延迟的 Win32 OLE Drop（AccessKit UIA 已在显窗前轻量子类化）。
                let window_revealed =
                    entry.state.visible || entry.window.is_visible() == Some(true);
                if let Some(attach_drop) = entry
                    .deferred_integrations
                    .poll_attach_after_reveal(window_revealed)
                {
                    if attach_drop {
                        let existing_drop = entry.user_data.inbound_drop_reg.take();
                        if existing_drop.is_some() {
                            entry.user_data.inbound_drop_reg.set(existing_drop);
                        } else {
                            let elevation = crate::drag_bridge::current_process_elevation();
                            let reg = crate::drag_bridge::install_inbound_drop_bridge(
                                entry.hwnd.0 as isize,
                                elevation,
                                WindowDropSink {
                                    hwnd: entry.hwnd.0 as isize,
                                    user_data: Rc::downgrade(&entry.user_data),
                                },
                            );
                            entry.user_data.inbound_drop_reg.set(Some(reg));
                        }
                    }
                }
                if let Some(a11y) = entry.a11y.as_mut() {
                    if pump_a11y(&mut app, a11y, &mut entry.state, &entry.window) == Flow::Exit {
                        break 'main_loop;
                    }
                }
            }

            for (_, popup_entry) in &mut popup_windows {
                if popup_entry.state.pacer.is_suspended() {
                    continue;
                }
                let redraw = popup_entry
                    .user_data
                    .redraw_requested
                    .swap(false, Ordering::AcqRel);
                let should_render = crate::pacing::evaluate_window_render_gate(
                    &mut popup_entry.state.pacer,
                    redraw,
                    app_wake_due,
                    frame_now,
                );
                if should_render {
                    popup_entry.state.pacer.clear_pending_frame();
                    if app.frame(&mut popup_entry.state, &popup_entry.window) == Flow::Exit {
                        break 'main_loop;
                    }
                }
            }

            // 响应应用侧的原生弹出窗关闭与同步（创建/重定位）请求。
            for close_id in app.take_popup_close_requests() {
                if let Some(crate::popup_host::PopupSyncAction::Close { id, .. }) =
                    popup_registry.close_popup(close_id)
                {
                    if let Some(pos) = popup_windows.iter().position(|(pid, _)| *pid == id) {
                        let (_, popup_entry) = popup_windows.remove(pos);
                        app.window_closing(&popup_entry.window);
                        if !popup_entry.window.is_destroyed() {
                            let _ = unsafe { DestroyWindow(popup_entry.hwnd) };
                        }
                    }
                }
            }

            for (popup_id, popup_cfg) in app.take_popup_sync_requests() {
                let Some(action) = popup_registry.sync_popup(popup_id, popup_cfg) else {
                    continue;
                };
                match action {
                    crate::popup_host::PopupSyncAction::Create { id, config, .. } => {
                        let owner_hwnd = windows
                            .iter()
                            .find(|w| {
                                crate::windows::WindowId(w.window.raw_win32_hwnd() as u64)
                                    == config.owner
                            })
                            .or_else(|| windows.first())
                            .map(|w| w.hwnd);
                        if let Ok(mut popup_entry) = create_native_popup_window(
                            class_name, hinstance, owner_hwnd, id, &config,
                        ) {
                            let popup_win_id = crate::windows::WindowId(
                                popup_entry.window.raw_win32_hwnd() as u64,
                            );
                            let _ = popup_registry.bind_native_window(id, popup_win_id);
                            popup_entry
                                .state
                                .pacer
                                .set_high_res_timer_available(high_res_available);
                            if let Some(hz) = popup_entry.window.refresh_rate_hz() {
                                popup_entry.state.pacer.set_display_refresh_hz(hz);
                            }
                            app.window_created(&mut popup_entry.state, &popup_entry.window);
                            popup_windows.push((id, popup_entry));
                        }
                    }
                    crate::popup_host::PopupSyncAction::Reposition { id, config, .. } => {
                        if let Some((_, popup_entry)) =
                            popup_windows.iter().find(|(pid, _)| *pid == id)
                        {
                            reposition_native_popup_window(popup_entry.hwnd, &config);
                        }
                    }
                    crate::popup_host::PopupSyncAction::Close { id, .. } => {
                        if let Some(pos) = popup_windows.iter().position(|(pid, _)| *pid == id) {
                            let (_, popup_entry) = popup_windows.remove(pos);
                            app.window_closing(&popup_entry.window);
                            if !popup_entry.window.is_destroyed() {
                                let _ = unsafe { DestroyWindow(popup_entry.hwnd) };
                            }
                        }
                    }
                }
            }
            popup_windows.retain(|(_, entry)| !entry.window.is_destroyed());

            while let Some(extra_config) = app.take_window_request() {
                let target_class = if super::style_bits::should_use_layered_ghost_class(
                    extra_config.role,
                    extra_config.floating_policy,
                ) {
                    ghost_class_name
                } else {
                    class_name
                };
                let Ok(mut entry) = create_native_window(target_class, hinstance, &extra_config)
                else {
                    break;
                };
                entry
                    .state
                    .pacer
                    .set_high_res_timer_available(high_res_available);
                if let Some(hz) = entry.window.refresh_rate_hz() {
                    entry.state.pacer.set_display_refresh_hz(hz);
                }
                app.window_created(&mut entry.state, &entry.window);
                windows.push(entry);
            }

            // 响应应用侧显式关闭窗口请求，销毁对应原生 HWND 并级联回收其名下原生弹出窗。
            for close_id in app.take_window_close_requests() {
                if let Some(pos) = windows.iter().position(|e| {
                    crate::windows::WindowId(e.window.raw_win32_hwnd() as u64) == close_id
                }) {
                    let entry = windows.remove(pos);
                    let closed_was_primary = entry.window.id() == primary_id;
                    for action in popup_registry.close_for_owner(close_id) {
                        if let crate::popup_host::PopupSyncAction::Close { id, .. } = action {
                            if let Some(ppos) = popup_windows.iter().position(|(pid, _)| *pid == id)
                            {
                                let (_, popup_entry) = popup_windows.remove(ppos);
                                app.window_closing(&popup_entry.window);
                                if !popup_entry.window.is_destroyed() {
                                    let _ = unsafe { DestroyWindow(popup_entry.hwnd) };
                                }
                            }
                        }
                    }
                    app.window_closing(&entry.window);
                    if !entry.window.is_destroyed() {
                        let _ = unsafe { DestroyWindow(entry.hwnd) };
                    }
                    if closed_was_primary {
                        if let Some(next_primary) = windows.first() {
                            primary_id = next_primary.window.id();
                            primary_hwnd_atomic
                                .store(next_primary.window.raw_win32_hwnd(), Ordering::Release);
                        } else {
                            primary_hwnd_atomic.store(0, Ordering::Release);
                        }
                    }
                }
            }

            windows.retain(|entry| !entry.window.is_destroyed());
            if windows.is_empty() {
                break;
            }
            for (sync_id, sync) in app.take_pending_floating_syncs() {
                if let Some(entry) = windows
                    .iter_mut()
                    .find(|e| crate::windows::WindowId(e.window.raw_win32_hwnd() as u64) == sync_id)
                {
                    apply_floating_live_sync(&entry.window, sync);
                    if let Some(vis) = sync.visible {
                        entry.state.visible = vis;
                        entry.state.pacer.set_visible(vis);
                        if vis {
                            entry.state.occluded = false;
                            entry.state.minimized = false;
                            entry.state.pacer.set_occluded(false);
                            entry.state.pacer.set_minimized(false);
                            entry.state.pacer.request_frame(Instant::now());
                        }
                    } else if sync.outer_rect.is_some()
                        || sync.request_redraw
                        || sync.visual_stealth == Some(false)
                        || sync.visual_alpha.is_some()
                    {
                        entry.state.pacer.request_frame(Instant::now());
                    }
                }
            }
            for (sync_id, sync) in app.take_pending_shield_syncs() {
                if let Some(entry) = windows
                    .iter_mut()
                    .find(|e| crate::windows::WindowId(e.window.raw_win32_hwnd() as u64) == sync_id)
                {
                    apply_content_shield_live_sync(&entry.window, &mut entry.state, &sync);
                }
            }
            for activate_id in app.take_pending_window_activations() {
                if let Some(entry) = windows.iter_mut().find(|e| {
                    crate::windows::WindowId(e.window.raw_win32_hwnd() as u64) == activate_id
                }) {
                    entry.window.activate_foreground();
                    entry.state.visible = true;
                    entry.state.occluded = false;
                    entry.state.minimized = false;
                    entry.state.pacer.set_visible(true);
                    entry.state.pacer.set_occluded(false);
                    entry.state.pacer.set_minimized(false);
                    entry.state.pacer.request_frame(Instant::now());
                }
            }
            if !windows.iter().any(|e| e.window.id() == primary_id) {
                if let Some(next_primary) = windows.first() {
                    primary_id = next_primary.window.id();
                    primary_hwnd_atomic
                        .store(next_primary.window.raw_win32_hwnd(), Ordering::Release);
                }
            }

            // 将本轮帧末新产生的重绘标记收敛至节拍器 `pending_frame`，移除无条件 `any_redraw` 忙等短路。
            let now = Instant::now();
            for entry in &mut windows {
                if entry
                    .user_data
                    .redraw_requested
                    .swap(false, Ordering::AcqRel)
                {
                    entry.state.pacer.request_frame(now);
                }
            }
            for (_, popup_entry) in &mut popup_windows {
                if popup_entry
                    .user_data
                    .redraw_requested
                    .swap(false, Ordering::AcqRel)
                {
                    popup_entry.state.pacer.request_frame(now);
                }
            }

            let deadline = crate::pacing::compute_global_next_wake(
                windows
                    .iter()
                    .chain(popup_windows.iter().map(|(_, p)| p))
                    .map(|e| &e.state.pacer),
                app.next_wake(),
                now,
            );
            let wait = deadline.map(|t| t.saturating_duration_since(now));
            MainLoopHeartbeat::global().set_phase(MainLoopPhase::IdleSleep);
            wait_for_events_or_deadline(high_res_timer.as_ref(), wait);
            MainLoopHeartbeat::global().set_phase(MainLoopPhase::EventDispatch);
        }

        primary_hwnd_atomic.store(0, Ordering::Release);
        for (_, popup_entry) in popup_windows.drain(..) {
            app.window_closing(&popup_entry.window);
            if !popup_entry.window.is_destroyed() {
                let _ = unsafe { DestroyWindow(popup_entry.hwnd) };
            }
        }
        for entry in windows.drain(..) {
            app.window_closing(&entry.window);
            if !entry.window.is_destroyed() {
                let _ = unsafe { DestroyWindow(entry.hwnd) };
            }
        }

        Ok(())
    }

    #[cfg(test)]
    mod ime_preedit_tests {
        use super::preedit_is_new;

        #[test]
        fn repeated_reads_of_the_same_composition_are_not_republished() {
            // 轮询会在每个通知/按键后重复读到同一份组合串。
            let mut last = String::new();
            assert!(preedit_is_new(&mut last, "ni"));
            assert!(!preedit_is_new(&mut last, "ni"));
            assert!(preedit_is_new(&mut last, "nih"));
            assert!(
                preedit_is_new(&mut last, ""),
                "a commit must clear the preedit held by the host"
            );
        }

        #[test]
        fn high_res_waitable_timer_arms_or_falls_back_cleanly() {
            use super::{HighResWaitableTimer, wait_for_events_or_deadline};
            use std::time::Duration;

            // 在支持的 Windows 10 1803+ 系统上应可创建并成功装填，零时长拒绝装填以触发回退；
            // 在不支持的系统上 `try_create` 返回 `None`，`wait_for_events_or_deadline` 优雅回退。
            if let Some(timer) = HighResWaitableTimer::try_create() {
                assert!(!timer.arm(Duration::ZERO));
                assert!(timer.arm(Duration::from_millis(1)));
                wait_for_events_or_deadline(Some(&timer), Some(Duration::from_micros(100)));
            } else {
                wait_for_events_or_deadline(None, Some(Duration::from_micros(100)));
            }
        }
    }
}

#[cfg(test)]
mod style_tests {
    use super::style_bits::*;
    use super::*;

    fn config(decorations: bool, resizable: bool) -> WindowConfig {
        WindowConfig {
            decorations,
            resizable,
            ..Default::default()
        }
    }

    #[test]
    fn decorated_windows_keep_the_system_caption() {
        let resizable_style = compute_window_style(&config(true, true));
        assert_eq!(resizable_style, WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN);
        assert_ne!(resizable_style & WS_CAPTION, 0);
        assert_ne!(resizable_style & WS_THICKFRAME, 0);
        assert_ne!(resizable_style & WS_CLIPCHILDREN, 0);

        let fixed_style = compute_window_style(&config(true, false));
        assert_eq!(
            fixed_style,
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN
        );
        assert_ne!(fixed_style & WS_CLIPCHILDREN, 0);
    }

    #[test]
    fn borderless_windows_keep_overlapped_caption_for_dwm_animations() {
        // 无边框可缩放窗口必须使用完整的 WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN（保留 WS_CAPTION、
        // WS_SYSMENU 与 WS_THICKFRAME，不使用 WS_POPUP），确保 DWM 保留最小化/最大化系统动画、
        // 阴影、Win11 圆角与 Snap Layouts，且默认裁剪子窗口区域；非客户区由 WM_NCCALCSIZE 归零。
        let resizable_style = compute_window_style(&config(false, true));
        assert_eq!(resizable_style, WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN);
        assert_ne!(resizable_style & WS_CAPTION, 0);
        assert_ne!(resizable_style & WS_THICKFRAME, 0);
        assert_eq!(resizable_style & WS_POPUP, 0);
        assert_ne!(resizable_style & WS_MINIMIZEBOX, 0);
        assert_ne!(resizable_style & WS_MAXIMIZEBOX, 0);
        assert_ne!(resizable_style & WS_CLIPCHILDREN, 0);
        assert_ne!(
            resizable_style & WS_SYSMENU,
            0,
            "borderless standard window must keep WS_SYSMENU for DWM frame, system menu, and Win11 rounded corners"
        );

        // 不可缩放的无边框窗口保留 WS_CAPTION、WS_SYSMENU、WS_MINIMIZEBOX 与 WS_CLIPCHILDREN，
        // 去掉 WS_THICKFRAME 与 WS_MAXIMIZEBOX。
        let fixed_style = compute_window_style(&config(false, false));
        assert_eq!(
            fixed_style,
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN
        );
        assert_ne!(fixed_style & WS_CAPTION, 0);
        assert_eq!(fixed_style & WS_THICKFRAME, 0);
        assert_eq!(fixed_style & WS_MAXIMIZEBOX, 0);
        assert_eq!(fixed_style & WS_POPUP, 0);
        assert_ne!(fixed_style & WS_SYSMENU, 0);
        assert_ne!(fixed_style & WS_CLIPCHILDREN, 0);
    }

    #[test]
    fn deferred_maximized_bounds_preserves_normal_rect_and_uses_work_area() {
        let current = crate::ScreenRect::new(120, 80, 1280, 800);
        let (normal, work) =
            resolve_deferred_maximized_bounds(None, Some(current), (0, 0, 2560, 1400));
        assert_eq!(normal, Some(current));
        assert_eq!(work, crate::ScreenRect::new(0, 0, 2560, 1400));

        let explicit = crate::ScreenRect::new(200, 100, 1000, 700);
        let (normal_explicit, work_secondary) =
            resolve_deferred_maximized_bounds(Some(explicit), Some(current), (2560, 0, 4480, 1040));
        assert_eq!(normal_explicit, Some(explicit));
        assert_eq!(work_secondary, crate::ScreenRect::new(2560, 0, 1920, 1040));
    }

    #[test]
    fn ghost_windows_use_pure_popup_without_caption() {
        let mut cfg = config(false, false);
        cfg.role = crate::floating::WindowRole::Ghost;
        let style = compute_window_style(&cfg);
        assert_eq!(style, WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN);
        assert_eq!(style & WS_CAPTION, 0);
    }

    #[test]
    fn ghost_and_click_through_windows_use_layered_class_without_cs_owndc() {
        let ghost_policy = crate::floating::FloatingWindowPolicy::drag_proxy_default();
        assert!(should_use_layered_ghost_class(
            crate::floating::WindowRole::Ghost,
            ghost_policy,
        ));
        let ghost_bits = window_class_style_bits(true);
        assert_eq!(ghost_bits & (CS_OWNDC | CS_CLASSDC), 0);
        assert_ne!(ghost_bits & (CS_HREDRAW | CS_VREDRAW), 0);

        let std_policy = crate::floating::FloatingWindowPolicy::default();
        assert!(!should_use_layered_ghost_class(
            crate::floating::WindowRole::Standard,
            std_policy,
        ));
        let std_bits = window_class_style_bits(false);
        assert_eq!(std_bits & (CS_OWNDC | CS_CLASSDC), 0);
        assert_eq!(std_bits & (CS_HREDRAW | CS_VREDRAW), 0);

        // Even a non-ghost floating window with click_through=true (which sets WS_EX_LAYERED)
        // must select the non-CS_OWNDC class.
        let mut click_through_policy =
            crate::floating::FloatingWindowPolicy::floating_island_default();
        click_through_policy.click_through = true;
        assert!(should_use_layered_ghost_class(
            crate::floating::WindowRole::FloatingIsland,
            click_through_policy,
        ));
    }

    #[test]
    fn no_redirection_bitmap_only_applies_to_standard_non_click_through_windows() {
        use crate::floating::{
            FloatingWindowPolicy, WIN32_WS_EX_LAYERED, WIN32_WS_EX_TRANSPARENT, WindowRole,
        };

        // 默认（Lavapipe / 回退路径）：绝不设置 WS_EX_NOREDIRECTIONBITMAP。
        let default_cfg = config(false, true);
        assert!(!default_cfg.win32_no_redirection_bitmap);
        assert!(!should_use_no_redirection_bitmap(&default_cfg));
        assert_eq!(
            compute_window_ex_style(&default_cfg) & WS_EX_NOREDIRECTIONBITMAP,
            0
        );

        // 显式开启且为普通顶层窗（非穿透）：应设置 WS_EX_NOREDIRECTIONBITMAP 且不含 WS_EX_LAYERED。
        let dcomp_cfg = config(false, true).with_win32_no_redirection_bitmap(true);
        assert!(should_use_no_redirection_bitmap(&dcomp_cfg));
        let dcomp_ex = compute_window_ex_style(&dcomp_cfg);
        assert_ne!(dcomp_ex & WS_EX_NOREDIRECTIONBITMAP, 0);
        assert_eq!(dcomp_ex & WIN32_WS_EX_LAYERED, 0);

        // 普通窗但开启了 click_through（纯穿透）：严禁设置 WS_EX_NOREDIRECTIONBITMAP，保留 WS_EX_LAYERED。
        let mut ct_cfg = dcomp_cfg.clone();
        ct_cfg.floating_policy.click_through = true;
        assert!(!should_use_no_redirection_bitmap(&ct_cfg));
        let ct_ex = compute_window_ex_style(&ct_cfg);
        assert_eq!(ct_ex & WS_EX_NOREDIRECTIONBITMAP, 0);
        assert_ne!(ct_ex & (WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT), 0);

        // 幽灵窗与浮窗即使显式传 true 也绝不设置 WS_EX_NOREDIRECTIONBITMAP。
        let mut ghost_cfg = dcomp_cfg.clone();
        ghost_cfg.role = WindowRole::Ghost;
        ghost_cfg.floating_policy = FloatingWindowPolicy::drag_proxy_default();
        assert!(!should_use_no_redirection_bitmap(&ghost_cfg));
        assert_eq!(
            compute_window_ex_style(&ghost_cfg) & WS_EX_NOREDIRECTIONBITMAP,
            0
        );

        let mut island_cfg = dcomp_cfg;
        island_cfg.role = WindowRole::FloatingIsland;
        island_cfg.floating_policy = FloatingWindowPolicy::floating_island_default();
        assert!(!should_use_no_redirection_bitmap(&island_cfg));
        assert_eq!(
            compute_window_ex_style(&island_cfg) & WS_EX_NOREDIRECTIONBITMAP,
            0
        );
    }

    #[test]
    fn coalescing_move_events_retains_only_the_latest_position() {
        let mut queue = Vec::new();
        for x in 100..=150 {
            push_coalesced_event(&mut queue, PlatformEvent::Moved { x, y: x * 2 });
        }
        assert_eq!(
            queue,
            vec![PlatformEvent::Moved { x: 150, y: 300 }],
            "a burst of WM_MOVE messages must coalesce into a single final Moved event"
        );
    }

    #[test]
    fn coalescing_keeps_resize_and_move_events_independent() {
        use crate::resize::Extent;
        let mut queue = Vec::new();
        push_coalesced_event(&mut queue, PlatformEvent::Moved { x: 10, y: 20 });
        push_coalesced_event(&mut queue, PlatformEvent::Resized(Extent::new(800, 600)));
        push_coalesced_event(&mut queue, PlatformEvent::Moved { x: 30, y: 40 });
        push_coalesced_event(&mut queue, PlatformEvent::Resized(Extent::new(1024, 768)));
        assert_eq!(
            queue,
            vec![
                PlatformEvent::Moved { x: 30, y: 40 },
                PlatformEvent::Resized(Extent::new(1024, 768)),
            ],
            "move and resize events must each coalesce without swallowing the other"
        );
    }

    #[test]
    fn coalescing_resize_events_retains_only_the_latest_extent() {
        use crate::resize::Extent;
        let mut queue = Vec::new();
        for w in 1000..=1050 {
            push_coalesced_event(&mut queue, PlatformEvent::Resized(Extent::new(w, 700)));
        }
        assert_eq!(
            queue,
            vec![PlatformEvent::Resized(Extent::new(1050, 700))],
            "a burst of WM_SIZE messages must coalesce into a single final Resized event"
        );
    }

    #[test]
    fn wts_session_change_classifier_maps_lock_unlock_and_switch_events() {
        use crate::window::SystemSessionEvent;
        assert_eq!(
            classify_wts_session_change(WIN32_WTS_SESSION_LOCK),
            Some(SystemSessionEvent::SessionLocked)
        );
        assert_eq!(
            classify_wts_session_change(WIN32_WTS_SESSION_UNLOCK),
            Some(SystemSessionEvent::SessionUnlocked)
        );
        assert_eq!(
            classify_wts_session_change(WIN32_WTS_CONSOLE_DISCONNECT),
            Some(SystemSessionEvent::SessionSwitched)
        );
        assert_eq!(
            classify_wts_session_change(WIN32_WTS_REMOTE_DISCONNECT),
            Some(SystemSessionEvent::SessionSwitched)
        );
        assert_eq!(
            classify_wts_session_change(WIN32_WTS_SESSION_LOGOFF),
            Some(SystemSessionEvent::SessionSwitched)
        );
        // 连接/登录/未知通知码应被忽略。
        assert_eq!(classify_wts_session_change(0x1), None);
        assert_eq!(classify_wts_session_change(0x3), None);
        assert_eq!(classify_wts_session_change(0x5), None);
        assert_eq!(classify_wts_session_change(0x9), None);
        assert_eq!(classify_wts_session_change(0xFF), None);
    }

    #[test]
    fn power_broadcast_classifier_maps_suspend_and_resume_events() {
        use crate::window::SystemSessionEvent;
        assert_eq!(
            classify_power_broadcast(WIN32_PBT_APMSUSPEND),
            Some(SystemSessionEvent::PowerSuspending)
        );
        assert_eq!(
            classify_power_broadcast(WIN32_PBT_APMRESUMESUSPEND),
            Some(SystemSessionEvent::PowerResumed)
        );
        assert_eq!(
            classify_power_broadcast(WIN32_PBT_APMRESUMEAUTOMATIC),
            Some(SystemSessionEvent::PowerResumed)
        );
        assert_eq!(
            classify_power_broadcast(WIN32_PBT_APMRESUMECRITICAL),
            Some(SystemSessionEvent::PowerResumed)
        );
        // 电源交直流切换（PBT_APMPOWERSTATUSCHANGE = 0x000A）与电源设置变更（0x8013）应被忽略。
        assert_eq!(classify_power_broadcast(0x000A), None);
        assert_eq!(classify_power_broadcast(0x8013), None);
        assert_eq!(classify_power_broadcast(0x0000), None);
    }

    #[test]
    fn coalescing_preserves_size_minimized_and_system_session_events_amid_resize_bursts() {
        use crate::resize::Extent;
        use crate::window::SystemSessionEvent;
        let mut queue = Vec::new();
        let mut minimized = false;

        // 连续高频 WM_SIZE 缩放后发生系统级最小化（SIZE_MINIMIZED），最小化事件必须无损保留。
        for w in 900..=920 {
            let t = enqueue_win32_size_event(
                &mut queue,
                &mut minimized,
                WIN32_SIZE_RESTORED,
                w,
                600,
                false,
            );
            assert!(matches!(
                t,
                Win32SizeTransition::Updated { resized: true, .. }
            ));
        }
        assert_eq!(
            enqueue_win32_size_event(&mut queue, &mut minimized, WIN32_SIZE_MINIMIZED, 0, 0, true),
            Win32SizeTransition::EnteredMinimized
        );
        // 重复的 SIZE_MINIMIZED 应幂等忽略，不重复排队。
        assert_eq!(
            enqueue_win32_size_event(&mut queue, &mut minimized, WIN32_SIZE_MINIMIZED, 0, 0, true),
            Win32SizeTransition::NoOp
        );
        // 最小化期间叠加系统锁屏与挂起广播，同样不得被合并吞没。
        push_coalesced_event(
            &mut queue,
            PlatformEvent::SystemSession(SystemSessionEvent::SessionLocked),
        );
        push_coalesced_event(
            &mut queue,
            PlatformEvent::SystemSession(SystemSessionEvent::PowerSuspending),
        );
        // 随后恢复窗口尺寸，旧 Resized 被原地合并，而 Minimized(true)/SystemSession/Minimized(false) 均完整保留。
        assert_eq!(
            enqueue_win32_size_event(
                &mut queue,
                &mut minimized,
                WIN32_SIZE_RESTORED,
                1280,
                720,
                false
            ),
            Win32SizeTransition::Updated {
                was_minimized: true,
                exited_minimized: true,
                resized: true,
            }
        );

        assert_eq!(
            queue,
            vec![
                PlatformEvent::Resized(Extent::new(1280, 720)),
                PlatformEvent::Minimized(true),
                PlatformEvent::SystemSession(SystemSessionEvent::SessionLocked),
                PlatformEvent::SystemSession(SystemSessionEvent::PowerSuspending),
                PlatformEvent::Minimized(false),
            ]
        );
    }

    #[test]
    fn nc_min_button_routes_to_controlled_event_only_when_shield_policy_requests_it() {
        use crate::content_shield::WindowContentShieldPolicy;

        let disabled = WindowContentShieldPolicy::disabled();
        assert_eq!(
            resolve_win32_nc_min_button_action(true, disabled),
            Win32NcMinButtonAction::PassThrough
        );
        assert_eq!(
            resolve_win32_nc_min_button_action(false, disabled),
            Win32NcMinButtonAction::DirectMinimize
        );

        let intercept_only = WindowContentShieldPolicy {
            intercept_nc_minimize_button: true,
            ..WindowContentShieldPolicy::disabled()
        };
        assert_eq!(
            resolve_win32_nc_min_button_action(false, intercept_only),
            Win32NcMinButtonAction::EmitMinimizeRequested
        );

        let cloak_on_min = WindowContentShieldPolicy {
            cloak_on_minimize: true,
            ..WindowContentShieldPolicy::disabled()
        };
        assert_eq!(
            resolve_win32_nc_min_button_action(false, cloak_on_min),
            Win32NcMinButtonAction::EmitMinimizeRequested
        );
        assert_eq!(
            resolve_win32_nc_min_button_action(true, cloak_on_min),
            Win32NcMinButtonAction::PassThrough
        );
    }

    #[test]
    fn relative_due_time_converts_duration_to_negative_100ns_units() {
        use std::time::Duration;
        assert_eq!(duration_to_win32_relative_due_time(Duration::ZERO), 0);
        assert_eq!(
            duration_to_win32_relative_due_time(Duration::from_nanos(50)),
            -1
        );
        assert_eq!(
            duration_to_win32_relative_due_time(Duration::from_micros(500)),
            -5_000
        );
        assert_eq!(
            duration_to_win32_relative_due_time(Duration::from_millis(8)),
            -80_000
        );
        assert_eq!(
            duration_to_win32_relative_due_time(Duration::MAX),
            -i64::MAX
        );
    }

    #[test]
    fn mouse_leave_suppression_protects_active_capture_from_false_leave() {
        assert!(should_suppress_mouse_leave(true, false));
        assert!(should_suppress_mouse_leave(true, true));
        assert!(should_suppress_mouse_leave(false, true));
        assert!(!should_suppress_mouse_leave(false, false));
        assert!(!should_emit_nc_mouse_leave_sentinel(false, true));
        assert!(!should_emit_nc_mouse_leave_sentinel(true, false));
        assert!(should_emit_nc_mouse_leave_sentinel(false, false));
    }

    #[test]
    fn alt_menu_and_sc_keymenu_are_swallowed_while_sc_close_passes_through() {
        // VK_MENU / VK_LMENU / VK_RMENU 均被吞掉
        assert!(should_swallow_sys_key_up(0x12));
        assert!(should_swallow_sys_key_up(0xA4));
        assert!(should_swallow_sys_key_up(0xA5));
        // F4 (0x73) 等常规键放行
        assert!(!should_swallow_sys_key_up(0x73));

        // SC_KEYMENU (0xF100) 及其带低 4 位系统标志的变体均被吞掉
        assert!(should_swallow_sys_command(0xF100));
        assert!(should_swallow_sys_command(0xF104));
        // SC_CLOSE (0xF060) / SC_MINIMIZE (0xF020) 放行
        assert!(!should_swallow_sys_command(0xF060));
        assert!(!should_swallow_sys_command(0xF020));

        // Alt+Space 对应的 SC_KEYMENU + VK_SPACE(0x20) 必须被识别为系统菜单请求并放行
        assert!(is_alt_space_sys_command(0xF100, 0x20));
        assert!(!is_alt_space_sys_command(0xF100, 0));
        assert!(!is_alt_space_sys_command(0xF060, 0x20));
    }

    #[cfg(windows)]
    #[test]
    fn vk_processkey_recovers_physical_key_from_scan_code_when_allowed() {
        use ::windows::Win32::UI::Input::KeyboardAndMouse::VK_PROCESSKEY;

        // 0x2C 为美式键盘 Z 键的物理扫描码。
        let recovered = win32::translate_vk(VK_PROCESSKEY.0, 0x2C, true);
        match recovered {
            crate::PlatformKey::Character(ch) => {
                assert!(
                    ch.eq_ignore_ascii_case("z"),
                    "expected 'z' or 'Z', got {ch:?}"
                );
            }
            other => panic!("expected PlatformKey::Character for Z scan code, got {other:?}"),
        }

        // 未启用兜底（如 IME 激活中的按下事件）应保留 VK_PROCESSKEY 原义。
        let preserved = win32::translate_vk(VK_PROCESSKEY.0, 0x2C, false);
        assert_eq!(
            preserved,
            crate::PlatformKey::Other(u32::from(VK_PROCESSKEY.0))
        );

        // 扫描码为 0 时无法还原，应安全回退为 Other(VK_PROCESSKEY)。
        let zero_scan = win32::translate_vk(VK_PROCESSKEY.0, 0, true);
        assert_eq!(
            zero_scan,
            crate::PlatformKey::Other(u32::from(VK_PROCESSKEY.0))
        );
    }

    #[test]
    fn ghost_windows_skip_file_drops_and_passthrough_nchittest() {
        assert!(should_accept_file_drops(
            crate::floating::WindowRole::Standard
        ));
        assert!(should_accept_file_drops(
            crate::floating::WindowRole::FloatingIsland
        ));
        assert!(!should_accept_file_drops(
            crate::floating::WindowRole::Ghost
        ));

        assert_eq!(win32_nchittest_passthrough(true), Some(-1));
        assert_eq!(win32_nchittest_passthrough(false), None);
    }

    #[test]
    fn capture_lost_predicate_ignores_self_release_and_self_recapture() {
        assert!(should_emit_capture_lost(false, false));
        assert!(!should_emit_capture_lost(true, false));
        assert!(!should_emit_capture_lost(false, true));
        assert!(!should_emit_capture_lost(true, true));
    }

    #[test]
    fn detached_standard_window_shows_no_activate_without_blocking_later_mouse_activation() {
        let mut cfg = WindowConfig::default();
        assert!(!should_show_no_activate(&cfg));
        cfg.floating_policy.no_activate = true;
        assert!(should_show_no_activate(&cfg));
        assert!(!should_suppress_mouse_activate(
            crate::floating::WindowRole::Standard,
            true
        ));
        assert!(should_suppress_mouse_activate(
            crate::floating::WindowRole::Ghost,
            true
        ));
        assert!(should_suppress_mouse_activate(
            crate::floating::WindowRole::FloatingIsland,
            true
        ));
        assert!(!should_suppress_mouse_activate(
            crate::floating::WindowRole::FloatingIsland,
            false
        ));
    }

    #[test]
    fn borderless_nc_messages_suppress_gdi_frame_paint_while_decorated_passes_through() {
        const WM_SETTEXT_RAW: u32 = 0x000C;
        const WM_PAINT_RAW: u32 = 0x000F;
        const WM_ERASEBKGND_RAW: u32 = 0x0014;
        const WM_SETICON_RAW: u32 = 0x0080;
        const WM_NCPAINT_RAW: u32 = 0x0085;
        const WM_NCACTIVATE_RAW: u32 = 0x0086;
        const WM_NCUAHDRAWCAPTION_RAW: u32 = 0x00AE;
        const WM_NCUAHDRAWFRAME_RAW: u32 = 0x00AF;

        // 无边框窗口直接拦截 WM_NCPAINT / WM_NCUAH* / WM_ERASEBKGND，避免经典标题栏与边框 GDI 重绘。
        assert_eq!(
            resolve_borderless_nc_action(WM_NCPAINT_RAW, false),
            BorderlessNcAction::Return(0)
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_NCUAHDRAWCAPTION_RAW, false),
            BorderlessNcAction::Return(0)
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_NCUAHDRAWFRAME_RAW, false),
            BorderlessNcAction::Return(0)
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_ERASEBKGND_RAW, false),
            BorderlessNcAction::Return(1)
        );

        // WM_NCACTIVATE / WM_SETTEXT / WM_SETICON 必须临时摘除 WS_CAPTION 后透传 DefWindowProcW。
        assert_eq!(
            resolve_borderless_nc_action(WM_NCACTIVATE_RAW, false),
            BorderlessNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_SETTEXT_RAW, false),
            BorderlessNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_SETICON_RAW, false),
            BorderlessNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_PAINT_RAW, false),
            BorderlessNcAction::PassThrough
        );

        // 原生装饰窗口保留系统默认绘制，全部消息原样透传 DefWindowProcW。
        for msg in [
            WM_SETTEXT_RAW,
            WM_SETICON_RAW,
            WM_NCPAINT_RAW,
            WM_ERASEBKGND_RAW,
            WM_NCACTIVATE_RAW,
            WM_NCUAHDRAWCAPTION_RAW,
            WM_NCUAHDRAWFRAME_RAW,
            WM_PAINT_RAW,
        ] {
            assert_eq!(
                resolve_borderless_nc_action(msg, true),
                BorderlessNcAction::PassThrough,
                "decorated windows must pass through msg=0x{msg:04X}"
            );
        }

        // WM_NCCALCSIZE：最小化与装饰窗口透传；真全屏与 wparam == 0 返回 0；
        // 最大化忽略锚点返回 0；非最大化按不动边返回 WVR_ALIGN*，并与子类化边框完全一致。
        let top_left = crate::resize::ResizeAnchor::new(true, true);
        let left = crate::resize::ResizeAnchor::new(true, false);
        let top = crate::resize::ResizeAnchor::new(false, true);
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, true, false, false, false, top_left),
            BorderlessNcCalcSizeAction::PassThrough
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, true, true, true, true, top_left),
            BorderlessNcCalcSizeAction::PassThrough
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, false, true, false, true, top_left),
            BorderlessNcCalcSizeAction::ReturnZero
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, false, false, false, false, top_left),
            BorderlessNcCalcSizeAction::ReturnZero
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, false, false, true, true, top_left),
            BorderlessNcCalcSizeAction::AdjustAndReturn { wvr_flags: 0 }
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, false, false, false, true, left),
            BorderlessNcCalcSizeAction::AdjustAndReturn {
                wvr_flags: crate::resize::WIN32_WVR_ALIGNRIGHT,
            }
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, false, false, false, true, top),
            BorderlessNcCalcSizeAction::AdjustAndReturn {
                wvr_flags: crate::resize::WIN32_WVR_ALIGNBOTTOM,
            }
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(false, false, false, false, true, top_left),
            BorderlessNcCalcSizeAction::AdjustAndReturn {
                wvr_flags: crate::resize::WIN32_WVR_ALIGNRIGHT
                    | crate::resize::WIN32_WVR_ALIGNBOTTOM,
            }
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(true, false, false, false, false, top_left),
            BorderlessNcCalcSizeAction::PassThrough
        );
        assert_eq!(
            resolve_borderless_nccalcsize_action(true, false, false, false, true, top_left),
            BorderlessNcCalcSizeAction::PassThrough
        );
        // 主窗口与自定义边框子类化过程必须共享完全一致的 WM_NCCALCSIZE 决议。
        for is_iconic in [false, true] {
            for is_zoomed in [false, true] {
                for wparam_non_zero in [false, true] {
                    for anchor in [crate::resize::ResizeAnchor::NONE, left, top, top_left] {
                        assert_eq!(
                            resolve_borderless_nccalcsize_action(
                                false,
                                is_iconic,
                                false,
                                is_zoomed,
                                wparam_non_zero,
                                anchor,
                            ),
                            crate::win32_frame::resolve_subclass_nccalcsize_action(
                                is_iconic,
                                is_zoomed,
                                wparam_non_zero,
                                anchor,
                            ),
                        );
                    }
                }
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn modal_frame_min_interval_is_zero() {
        assert_eq!(
            win32::MODAL_FRAME_MIN_INTERVAL,
            std::time::Duration::ZERO,
            "modal WM_SIZE immediate frame must not drop latest size frames via time throttling"
        );
    }

    #[cfg(windows)]
    #[test]
    fn win32_nc_message_constants_match_borderless_nc_action_table() {
        use ::windows::Win32::UI::WindowsAndMessaging::{
            WM_ERASEBKGND, WM_NCACTIVATE, WM_NCPAINT, WM_SETICON, WM_SETTEXT,
        };

        assert_eq!(
            resolve_borderless_nc_action(WM_NCPAINT, false),
            BorderlessNcAction::Return(0)
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_ERASEBKGND, false),
            BorderlessNcAction::Return(1)
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_NCACTIVATE, false),
            BorderlessNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_SETTEXT, false),
            BorderlessNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_SETICON, false),
            BorderlessNcAction::PassThroughWithoutCaption
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_NCPAINT, true),
            BorderlessNcAction::PassThrough
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_ERASEBKGND, true),
            BorderlessNcAction::PassThrough
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_NCACTIVATE, true),
            BorderlessNcAction::PassThrough
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_SETTEXT, true),
            BorderlessNcAction::PassThrough
        );
        assert_eq!(
            resolve_borderless_nc_action(WM_SETICON, true),
            BorderlessNcAction::PassThrough
        );
    }

    #[test]
    fn sync_modifiers_emits_event_only_when_state_changes() {
        let mut cached = crate::window::Modifiers::default();

        // 修饰键未变化时不发射冗余事件。
        assert_eq!(
            sync_modifiers_if_changed(&mut cached, crate::window::Modifiers::default()),
            None
        );

        // 跨窗口切回前按下 Shift：应立即更新缓存并发射 ModifiersChanged。
        let shift_down = crate::window::Modifiers {
            shift: true,
            ..crate::window::Modifiers::default()
        };
        assert_eq!(
            sync_modifiers_if_changed(&mut cached, shift_down),
            Some(PlatformEvent::ModifiersChanged(shift_down))
        );
        assert_eq!(cached, shift_down);

        // 相同状态重复同步保持幂等。
        assert_eq!(sync_modifiers_if_changed(&mut cached, shift_down), None);

        // 失焦期间松开 Shift 后再点击鼠标：应清除粘滞状态并发射重置事件。
        let cleared = crate::window::Modifiers::default();
        assert_eq!(
            sync_modifiers_if_changed(&mut cached, cleared),
            Some(PlatformEvent::ModifiersChanged(cleared))
        );
        assert_eq!(cached, cleared);
    }

    #[test]
    fn cancel_mode_action_releases_capture_and_emits_capture_lost_only_when_active() {
        assert_eq!(
            resolve_cancel_mode_action(false, false, 0),
            CancelModePlan {
                release_capture: false,
                emit_capture_lost: false,
            }
        );
        assert_eq!(
            resolve_cancel_mode_action(true, false, 0),
            CancelModePlan {
                release_capture: true,
                emit_capture_lost: true,
            }
        );
        assert_eq!(
            resolve_cancel_mode_action(false, true, 0),
            CancelModePlan {
                release_capture: false,
                emit_capture_lost: true,
            }
        );
        assert_eq!(
            resolve_cancel_mode_action(false, false, MK_RBUTTON_MASK),
            CancelModePlan {
                release_capture: false,
                emit_capture_lost: true,
            }
        );
    }

    #[test]
    fn mouse_move_heal_recovers_swallowed_button_up_and_releases_capture() {
        // 正常左键拖拽中（wParam 包含 MK_LBUTTON）：不应触发自愈。
        let active = resolve_mouse_move_heal(MK_LBUTTON_MASK, true, true, MK_LBUTTON_MASK);
        assert!(active.released_buttons.is_empty());
        assert!(!active.should_release_capture);
        assert!(!active.emit_capture_lost);
        assert_eq!(active.next_pressed_mask, MK_LBUTTON_MASK);
        assert!(active.next_mouse_down_inside);

        // 外部截图工具/全局钩子吞掉 WM_LBUTTONUP 后，WM_MOUSEMOVE 的 wParam 为 0：
        // 必须释放捕获、补发 CaptureLost 与 Left Released。
        let healed = resolve_mouse_move_heal(0, true, true, MK_LBUTTON_MASK);
        assert_eq!(
            healed.released_buttons,
            vec![crate::window::MouseButton::Left]
        );
        assert!(healed.should_release_capture);
        assert!(healed.emit_capture_lost);
        assert_eq!(healed.next_pressed_mask, 0);
        assert!(!healed.next_mouse_down_inside);

        // 多键按住时仅右键被吞掉释放，左键仍按住：补发 Right Released 但不释放左键捕获。
        let partial = resolve_mouse_move_heal(
            MK_LBUTTON_MASK,
            true,
            true,
            MK_LBUTTON_MASK | MK_RBUTTON_MASK,
        );
        assert_eq!(
            partial.released_buttons,
            vec![crate::window::MouseButton::Right]
        );
        assert!(!partial.should_release_capture);
        assert!(partial.emit_capture_lost);
        assert_eq!(partial.next_pressed_mask, MK_LBUTTON_MASK);
        assert!(partial.next_mouse_down_inside);
    }

    #[test]
    fn non_modal_size_change_posts_wake_to_break_idle_sleep() {
        assert!(should_post_wake_on_size_change(1920, 1032, false));
        assert!(should_post_wake_on_size_change(960, 600, false));
        assert!(!should_post_wake_on_size_change(0, 600, false));
        assert!(!should_post_wake_on_size_change(960, 0, false));
        assert!(!should_post_wake_on_size_change(1920, 1032, true));
    }

    #[test]
    fn sys_color_change_and_wallpaper_setting_change_emit_wallpaper_refresh() {
        const WM_SYSCOLORCHANGE_ID: u32 = 0x0015;
        const WM_SETTINGCHANGE_ID: u32 = 0x001A;
        const SPI_SETDESKWALLPAPER_ID: usize = 0x0014;

        assert!(should_emit_wallpaper_changed_for_message(
            WM_SYSCOLORCHANGE_ID,
            0,
            None,
        ));
        assert!(should_emit_wallpaper_changed_for_message(
            WM_SETTINGCHANGE_ID,
            SPI_SETDESKWALLPAPER_ID,
            None,
        ));
        assert!(should_emit_wallpaper_changed_for_message(
            WM_SETTINGCHANGE_ID,
            0,
            Some("Wallpaper"),
        ));
        assert!(should_emit_wallpaper_changed_for_message(
            WM_SETTINGCHANGE_ID,
            0,
            Some("colors"),
        ));
        assert!(!should_emit_wallpaper_changed_for_message(
            WM_SETTINGCHANGE_ID,
            0,
            Some("ImmersiveColorSet"),
        ));
        assert!(!should_emit_wallpaper_changed_for_message(0x000F, 0, None));
    }

    #[test]
    fn wm_settingchange_intl_matches_case_insensitively_and_deduplicates_snapshots() {
        const WM_SETTINGCHANGE_ID: u32 = 0x001A;

        assert!(should_check_locale_format_for_message(
            WM_SETTINGCHANGE_ID,
            Some("intl"),
        ));
        assert!(should_check_locale_format_for_message(
            WM_SETTINGCHANGE_ID,
            Some("INTL"),
        ));
        assert!(should_check_locale_format_for_message(
            WM_SETTINGCHANGE_ID,
            Some("Intl"),
        ));
        assert!(!should_check_locale_format_for_message(
            WM_SETTINGCHANGE_ID,
            Some("ImmersiveColorSet"),
        ));
        assert!(!should_check_locale_format_for_message(
            WM_SETTINGCHANGE_ID,
            None,
        ));
        assert!(!should_check_locale_format_for_message(
            0x0015,
            Some("intl"),
        ));

        let iso = crate::system_date_time::PlatformDateTimeFormat::default();
        let us =
            crate::system_date_time::PlatformDateTimeFormat::fallback_for_locale(Some("en-US"));
        let mut cache = None;
        // 首次写入触发变更通知；连续相同快照被去重防抖；格式变化时再次触发。
        assert!(update_cached_date_time_format(&mut cache, iso.clone()));
        assert!(!update_cached_date_time_format(&mut cache, iso));
        assert!(update_cached_date_time_format(&mut cache, us.clone()));
        assert!(!update_cached_date_time_format(&mut cache, us));
    }

    #[test]
    fn outbound_drag_capture_isolation_suppresses_capture_lost_and_restores_on_drop() {
        assert!(!is_outbound_drag_capture_isolated());
        assert!(should_emit_capture_lost_with_drag(false, false, false));
        assert!(!should_emit_capture_lost_with_drag(false, false, true));

        {
            let _outer = enter_outbound_drag_capture_isolation();
            assert!(is_outbound_drag_capture_isolated());
            assert!(!should_emit_capture_lost_with_drag(
                false,
                false,
                is_outbound_drag_capture_isolated(),
            ));
            {
                let _inner = enter_outbound_drag_capture_isolation();
                assert!(is_outbound_drag_capture_isolated());
            }
            // 内层守卫释放后外层仍处于隔离态。
            assert!(is_outbound_drag_capture_isolated());
        }
        assert!(!is_outbound_drag_capture_isolated());
        assert!(should_emit_capture_lost_with_drag(
            false,
            false,
            is_outbound_drag_capture_isolated(),
        ));
    }
}

#[cfg(test)]
mod deferred_integration_tests {
    use super::*;

    #[test]
    fn hidden_window_defers_post_present_integrations_until_reveal() {
        let hidden_cfg = WindowConfig {
            visible: false,
            ..WindowConfig::default()
        };
        assert!(should_defer_post_present_integrations(&hidden_cfg));

        let mut state = DeferredWindowIntegrations::new(true, true);
        assert!(!state.is_attached());
        // 首帧尚未显窗前不触发挂载。
        assert_eq!(state.poll_attach_after_reveal(false), None);
        assert!(!state.is_attached());
        // 首帧呈现并显窗后触发一次性挂载（含 OLE Drop + A11y）。
        assert_eq!(state.poll_attach_after_reveal(true), Some(true));
        assert!(state.is_attached());
        // 后续帧严格幂等，不重复注册。
        assert_eq!(state.poll_attach_after_reveal(true), None);
    }

    #[test]
    fn explicit_defer_flag_defers_even_when_visible_and_respects_ghost_drop_policy() {
        let cfg = WindowConfig::default().with_defer_post_present_integrations(true);
        assert!(should_defer_post_present_integrations(&cfg));

        let mut ghost_state = DeferredWindowIntegrations::new(false, true);
        assert_eq!(ghost_state.poll_attach_after_reveal(true), Some(false));
        assert_eq!(ghost_state.poll_attach_after_reveal(true), None);
    }

    #[test]
    fn resolve_win32_paint_action_never_passes_through_and_requests_redraw_when_active() {
        assert_eq!(
            resolve_win32_paint_action(false, false),
            Win32PaintAction::ValidateAndRequestRedraw
        );
        assert_eq!(
            resolve_win32_paint_action(true, false),
            Win32PaintAction::ValidateOnly
        );
        assert_eq!(
            resolve_win32_paint_action(false, true),
            Win32PaintAction::ValidateOnly
        );
        assert_eq!(
            resolve_win32_paint_action(true, true),
            Win32PaintAction::ValidateOnly
        );
    }

    #[test]
    fn win32_a11y_always_attaches_before_show_even_when_deferred_or_hidden() {
        let deferred_cfg = WindowConfig::default().with_defer_post_present_integrations(true);
        let hidden_cfg = WindowConfig {
            visible: false,
            ..WindowConfig::default()
        };
        assert!(should_defer_post_present_integrations(&deferred_cfg));
        assert!(should_defer_post_present_integrations(&hidden_cfg));
        assert!(should_attach_win32_a11y_before_show(&deferred_cfg));
        assert!(should_attach_win32_a11y_before_show(&hidden_cfg));
    }
}
