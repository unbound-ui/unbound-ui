#![forbid(unsafe_op_in_unsafe_fn)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::floating::MonitorBounds;

pub const WIN32_LLMHF_INJECTED: u32 = 0x0000_0001;

pub const DEFAULT_WRAP_TOLERANCE_PX: i32 = 2;

pub const DEFAULT_MAX_STALE_PACKETS: u32 = 8;

pub const DEFAULT_KEY_HOLD_WATCHDOG_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RawPointerSample {
    pub x: i32,
    pub y: i32,
    pub injected: bool,
}

impl RawPointerSample {
    #[must_use]
    pub const fn hardware(x: i32, y: i32) -> Self {
        Self {
            x,
            y,
            injected: false,
        }
    }

    #[must_use]
    pub const fn injected(x: i32, y: i32) -> Self {
        Self {
            x,
            y,
            injected: true,
        }
    }

    #[must_use]
    pub const fn from_win32_ll(x: i32, y: i32, flags: u32) -> Self {
        Self {
            x,
            y,
            injected: (flags & WIN32_LLMHF_INJECTED) != 0,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PointerDelta {
    pub dx: i32,
    pub dy: i32,
}

impl PointerDelta {
    #[must_use]
    pub const fn new(dx: i32, dy: i32) -> Self {
        Self { dx, dy }
    }

    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.dx == 0 && self.dy == 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PointerWrapFilter {
    last_pos: Option<(i32, i32)>,
    pending_wrap: Option<(i32, i32)>,
    wrap_origin: Option<(i32, i32)>,
    wrap_tolerance_px: i32,
    max_stale_packets: u32,
    stale_packets_dropped: u32,
}

impl Default for PointerWrapFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl PointerWrapFilter {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            last_pos: None,
            pending_wrap: None,
            wrap_origin: None,
            wrap_tolerance_px: DEFAULT_WRAP_TOLERANCE_PX,
            max_stale_packets: DEFAULT_MAX_STALE_PACKETS,
            stale_packets_dropped: 0,
        }
    }

    #[must_use]
    pub const fn with_tolerance(mut self, tolerance_px: i32) -> Self {
        self.wrap_tolerance_px = if tolerance_px < 0 { 0 } else { tolerance_px };
        self
    }

    #[must_use]
    pub const fn with_max_stale_packets(mut self, max_packets: u32) -> Self {
        self.max_stale_packets = if max_packets == 0 { 1 } else { max_packets };
        self
    }

    pub fn reset(&mut self) {
        self.last_pos = None;
        self.pending_wrap = None;
        self.wrap_origin = None;
        self.stale_packets_dropped = 0;
    }

    pub fn set_anchor(&mut self, x: i32, y: i32) {
        self.last_pos = Some((x, y));
    }

    #[must_use]
    pub const fn last_pos(&self) -> Option<(i32, i32)> {
        self.last_pos
    }

    #[must_use]
    pub const fn pending_wrap(&self) -> Option<(i32, i32)> {
        self.pending_wrap
    }

    #[must_use]
    pub const fn wrap_origin(&self) -> Option<(i32, i32)> {
        self.wrap_origin
    }

    #[must_use]
    pub const fn stale_packets_dropped(&self) -> u32 {
        self.stale_packets_dropped
    }

    pub fn begin_wrap(&mut self, origin_x: i32, origin_y: i32, target_x: i32, target_y: i32) {
        self.wrap_origin = Some((origin_x, origin_y));
        self.pending_wrap = Some((target_x, target_y));
        self.stale_packets_dropped = 0;
    }

    pub fn cancel_wrap(&mut self) {
        self.pending_wrap = None;
        self.wrap_origin = None;
        self.stale_packets_dropped = 0;
    }

    pub fn feed(&mut self, sample: RawPointerSample) -> Option<PointerDelta> {
        let pos = (sample.x, sample.y);

        if sample.injected {
            if let Some(target) = self.pending_wrap {
                if self.within_tolerance(pos, target) {
                    self.last_pos = Some(pos);
                    self.pending_wrap = None;
                    self.wrap_origin = None;
                    self.stale_packets_dropped = 0;
                }
            }
            return None;
        }

        if let Some(target) = self.pending_wrap {
            if self.within_tolerance(pos, target) {
                self.last_pos = Some(pos);
                self.pending_wrap = None;
                self.wrap_origin = None;
                self.stale_packets_dropped = 0;
                return None;
            }

            if let Some(origin) = self.wrap_origin {
                let dist_to_origin = manhattan_distance_i64(pos, origin);
                let dist_to_target = manhattan_distance_i64(pos, target);
                if dist_to_origin <= dist_to_target {
                    self.stale_packets_dropped = self.stale_packets_dropped.saturating_add(1);
                    if self.stale_packets_dropped > self.max_stale_packets {
                        self.last_pos = Some(pos);
                        self.pending_wrap = None;
                        self.wrap_origin = None;
                        self.stale_packets_dropped = 0;
                    }
                    return None;
                }
            }

            self.pending_wrap = None;
            self.wrap_origin = None;
            self.stale_packets_dropped = 0;
            self.last_pos = Some(pos);
            let delta = PointerDelta::new(
                sample.x.saturating_sub(target.0),
                sample.y.saturating_sub(target.1),
            );
            return (!delta.is_zero()).then_some(delta);
        }

        let Some((lx, ly)) = self.last_pos else {
            self.last_pos = Some(pos);
            return None;
        };
        self.last_pos = Some(pos);
        let delta = PointerDelta::new(sample.x.saturating_sub(lx), sample.y.saturating_sub(ly));
        (!delta.is_zero()).then_some(delta)
    }

    #[inline]
    fn within_tolerance(&self, a: (i32, i32), b: (i32, i32)) -> bool {
        let dx = (i64::from(a.0) - i64::from(b.0)).abs();
        let dy = (i64::from(a.1) - i64::from(b.1)).abs();
        let tol = i64::from(self.wrap_tolerance_px);
        dx <= tol && dy <= tol
    }
}

#[inline]
fn manhattan_distance_i64(a: (i32, i32), b: (i32, i32)) -> i64 {
    (i64::from(a.0) - i64::from(b.0)).abs() + (i64::from(a.1) - i64::from(b.1)).abs()
}

#[must_use]
pub fn logical_to_physical_cursor_pos(
    logical_x: f32,
    logical_y: f32,
    monitor: &MonitorBounds,
) -> (i32, i32) {
    let scale = sanitize_scale_factor(monitor.scale_factor);
    let px = round_clamped_i32(f64::from(logical_x) * scale);
    let py = round_clamped_i32(f64::from(logical_y) * scale);
    (px, py)
}

#[must_use]
pub fn monitor_local_logical_to_physical(
    local_x: f32,
    local_y: f32,
    monitor: &MonitorBounds,
) -> (i32, i32) {
    let scale = sanitize_scale_factor(monitor.scale_factor);
    let ox = f64::from(monitor.monitor_rect.x);
    let oy = f64::from(monitor.monitor_rect.y);
    let px = round_clamped_i32(ox + f64::from(local_x) * scale);
    let py = round_clamped_i32(oy + f64::from(local_y) * scale);
    (px, py)
}

#[inline]
fn sanitize_scale_factor(scale_factor: f64) -> f64 {
    if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    }
}

#[inline]
fn round_clamped_i32(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    let rounded = value.round();
    if rounded <= f64::from(i32::MIN) {
        i32::MIN
    } else if rounded >= f64::from(i32::MAX) {
        i32::MAX
    } else {
        rounded as i32
    }
}

#[must_use]
pub fn set_cursor_pos_physical(x: i32, y: i32) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;
        // SAFETY: `SetCursorPos` 仅接收纯值坐标，无指针悬空或内存安全风险。
        unsafe { SetCursorPos(x, y) }.is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = (x, y);
        false
    }
}

#[must_use]
pub fn set_cursor_pos_logical(logical_x: f32, logical_y: f32, monitor: &MonitorBounds) -> bool {
    let (px, py) = logical_to_physical_cursor_pos(logical_x, logical_y, monitor);
    set_cursor_pos_physical(px, py)
}

#[cfg(windows)]
mod win32_hook {
    use std::sync::{Mutex, OnceLock};

    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, HHOOK, LLMHF_INJECTED, MSLLHOOKSTRUCT, SetWindowsHookExW,
        UnhookWindowsHookEx, WH_MOUSE_LL, WM_MOUSEMOVE,
    };

    use super::{PointerDelta, PointerWrapFilter, RawPointerSample};

    struct SharedHookState {
        filter: PointerWrapFilter,
        deltas: Vec<PointerDelta>,
        active_refs: usize,
        hook_raw: usize,
    }

    impl SharedHookState {
        const fn new() -> Self {
            Self {
                filter: PointerWrapFilter::new(),
                deltas: Vec::new(),
                active_refs: 0,
                hook_raw: 0,
            }
        }
    }

    static SHARED: OnceLock<Mutex<SharedHookState>> = OnceLock::new();

    fn shared() -> &'static Mutex<SharedHookState> {
        SHARED.get_or_init(|| Mutex::new(SharedHookState::new()))
    }

    unsafe extern "system" fn low_level_mouse_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        crate::crash_guard::guard_ffi_callback(
            "low_level_mouse_proc",
            || format!("code={code} wparam=0x{:X}", wparam.0),
            || {
                if code >= 0 && wparam.0 as u32 == WM_MOUSEMOVE && lparam.0 != 0 {
                    // SAFETY: 当 `code >= 0` 且消息为 `WM_MOUSEMOVE` 时，Win32 保证 `lparam` 指向有效的 `MSLLHOOKSTRUCT`。
                    let info = unsafe { *(lparam.0 as *const MSLLHOOKSTRUCT) };
                    let sample = RawPointerSample {
                        x: info.pt.x,
                        y: info.pt.y,
                        injected: (info.flags & LLMHF_INJECTED) != 0,
                    };
                    if let Ok(mut guard) = shared().try_lock() {
                        if let Some(delta) = guard.filter.feed(sample) {
                            guard.deltas.push(delta);
                        }
                    }
                }
                // SAFETY: 透传给钩子链中的下一个处理程序，符合 Win32 `WH_MOUSE_LL` 规范。
                unsafe { CallNextHookEx(None, code, wparam, lparam) }
            },
            || LRESULT(0),
        )
    }

    pub fn install() -> bool {
        let Ok(mut guard) = shared().lock() else {
            return false;
        };
        if guard.hook_raw != 0 {
            guard.active_refs = guard.active_refs.saturating_add(1);
            return true;
        }
        // SAFETY: `WH_MOUSE_LL` 允许传入 `None` 作为模块句柄且线程 ID 为 `0`，回调为静态 `extern "system"` 函数。
        let Ok(hook) =
            (unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), None, 0) })
        else {
            return false;
        };
        guard.hook_raw = hook.0 as usize;
        guard.active_refs = 1;
        true
    }

    pub fn uninstall() {
        let Ok(mut guard) = shared().lock() else {
            return;
        };
        if guard.active_refs == 0 {
            return;
        }
        guard.active_refs -= 1;
        if guard.active_refs == 0 && guard.hook_raw != 0 {
            let raw = guard.hook_raw;
            guard.hook_raw = 0;
            guard.filter.reset();
            guard.deltas.clear();
            let hook = HHOOK(raw as *mut core::ffi::c_void);
            // SAFETY: `hook` 由此前 `SetWindowsHookExW` 成功返回且仅在此处卸载一次。
            let _ = unsafe { UnhookWindowsHookEx(hook) };
        }
    }

    pub fn begin_wrap(origin_x: i32, origin_y: i32, target_x: i32, target_y: i32) {
        if let Ok(mut guard) = shared().lock() {
            guard
                .filter
                .begin_wrap(origin_x, origin_y, target_x, target_y);
        }
    }

    pub fn cancel_wrap() {
        if let Ok(mut guard) = shared().lock() {
            guard.filter.cancel_wrap();
        }
    }

    pub fn drain_deltas(out: &mut Vec<PointerDelta>) {
        if let Ok(mut guard) = shared().lock() {
            out.append(&mut guard.deltas);
        }
    }
}

#[derive(Debug)]
pub struct GlobalPointerTracker {
    filter: PointerWrapFilter,
    pending_deltas: Vec<PointerDelta>,
    hook_installed: bool,
}

impl Default for GlobalPointerTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl GlobalPointerTracker {
    #[must_use]
    pub fn new() -> Self {
        Self {
            filter: PointerWrapFilter::new(),
            pending_deltas: Vec::new(),
            hook_installed: false,
        }
    }

    #[must_use]
    pub fn with_filter(filter: PointerWrapFilter) -> Self {
        Self {
            filter,
            pending_deltas: Vec::new(),
            hook_installed: false,
        }
    }

    #[allow(clippy::needless_bool)]
    pub fn install_system_hook(&mut self) -> bool {
        if self.hook_installed {
            return true;
        }
        #[cfg(windows)]
        {
            let installed = win32_hook::install();
            self.hook_installed = installed;
            installed
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub fn uninstall_system_hook(&mut self) {
        if !self.hook_installed {
            return;
        }
        #[cfg(windows)]
        {
            win32_hook::uninstall();
        }
        self.hook_installed = false;
    }

    #[must_use]
    pub const fn is_hook_installed(&self) -> bool {
        self.hook_installed
    }

    #[must_use]
    pub const fn filter(&self) -> &PointerWrapFilter {
        &self.filter
    }

    pub fn filter_mut(&mut self) -> &mut PointerWrapFilter {
        &mut self.filter
    }

    pub fn feed_sample(&mut self, sample: RawPointerSample) -> Option<PointerDelta> {
        let delta = self.filter.feed(sample)?;
        self.pending_deltas.push(delta);
        Some(delta)
    }

    pub fn request_wrap_physical(
        &mut self,
        origin_x: i32,
        origin_y: i32,
        target_x: i32,
        target_y: i32,
    ) -> bool {
        self.filter
            .begin_wrap(origin_x, origin_y, target_x, target_y);
        #[cfg(windows)]
        if self.hook_installed {
            win32_hook::begin_wrap(origin_x, origin_y, target_x, target_y);
        }
        if set_cursor_pos_physical(target_x, target_y) {
            true
        } else {
            self.filter.cancel_wrap();
            #[cfg(windows)]
            if self.hook_installed {
                win32_hook::cancel_wrap();
            }
            false
        }
    }

    pub fn request_wrap_logical(
        &mut self,
        origin_x: i32,
        origin_y: i32,
        logical_x: f32,
        logical_y: f32,
        monitor: &MonitorBounds,
    ) -> bool {
        let (target_x, target_y) = logical_to_physical_cursor_pos(logical_x, logical_y, monitor);
        self.request_wrap_physical(origin_x, origin_y, target_x, target_y)
    }

    pub fn drain_deltas(&mut self) -> Vec<PointerDelta> {
        #[cfg(windows)]
        if self.hook_installed {
            win32_hook::drain_deltas(&mut self.pending_deltas);
        }
        core::mem::take(&mut self.pending_deltas)
    }
}

impl Drop for GlobalPointerTracker {
    fn drop(&mut self) {
        self.uninstall_system_hook();
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PhysicalKey {
    MouseLeft,
    MouseRight,
    MouseMiddle,
    MouseX1,
    MouseX2,
    Shift,
    LeftShift,
    RightShift,
    Control,
    LeftControl,
    RightControl,
    Alt,
    LeftAlt,
    RightAlt,
    Super,
    LeftSuper,
    RightSuper,
    Space,
    Escape,
    Tab,
    Enter,
    VirtualKey(u16),
}

impl PhysicalKey {
    #[must_use]
    pub const fn to_win32_vk(self) -> u16 {
        match self {
            Self::MouseLeft => 0x01,
            Self::MouseRight => 0x02,
            Self::MouseMiddle => 0x04,
            Self::MouseX1 => 0x05,
            Self::MouseX2 => 0x06,
            Self::Shift => 0x10,
            Self::LeftShift => 0xA0,
            Self::RightShift => 0xA1,
            Self::Control => 0x11,
            Self::LeftControl => 0xA2,
            Self::RightControl => 0xA3,
            Self::Alt => 0x12,
            Self::LeftAlt => 0xA4,
            Self::RightAlt => 0xA5,
            Self::Super | Self::LeftSuper => 0x5B,
            Self::RightSuper => 0x5C,
            Self::Space => 0x20,
            Self::Escape => 0x1B,
            Self::Tab => 0x09,
            Self::Enter => 0x0D,
            Self::VirtualKey(vk) => vk,
        }
    }
}

#[must_use]
pub fn is_key_physical_down(key: PhysicalKey) -> Option<bool> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        let query = |vk: u16| -> bool {
            // SAFETY: `GetAsyncKeyState` 为纯只读系统状态查询，接受任意 `i32` 键码且无内存安全风险。
            let state = unsafe { GetAsyncKeyState(i32::from(vk)) };
            ((state as u16) & 0x8000) != 0
        };
        let down = match key {
            PhysicalKey::Super => query(0x5B) || query(0x5C),
            other => query(other.to_win32_vk()),
        };
        Some(down)
    }
    #[cfg(not(windows))]
    {
        let _ = key;
        None
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum KeyReleaseReason {
    PhysicalKeyUp,
    WindowFocusLost,
}

#[derive(Clone, Debug)]
pub struct KeyHoldWatchdog {
    interval: Duration,
    held_keys: Vec<PhysicalKey>,
    last_poll: Option<Instant>,
    window_focused: bool,
}

impl Default for KeyHoldWatchdog {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyHoldWatchdog {
    #[must_use]
    pub fn new() -> Self {
        Self::with_interval(DEFAULT_KEY_HOLD_WATCHDOG_INTERVAL)
    }

    #[must_use]
    pub fn with_interval(interval: Duration) -> Self {
        let clamped = if interval.is_zero() {
            Duration::from_millis(1)
        } else {
            interval
        };
        Self {
            interval: clamped,
            held_keys: Vec::new(),
            last_poll: None,
            window_focused: true,
        }
    }

    #[must_use]
    pub const fn interval(&self) -> Duration {
        self.interval
    }

    #[must_use]
    pub fn is_watching(&self) -> bool {
        !self.held_keys.is_empty()
    }

    #[must_use]
    pub fn held_keys(&self) -> &[PhysicalKey] {
        &self.held_keys
    }

    pub fn track_key_down(&mut self, key: PhysicalKey) {
        if !self.held_keys.contains(&key) {
            self.held_keys.push(key);
        }
    }

    pub fn mark_key_up(&mut self, key: PhysicalKey) {
        self.held_keys.retain(|&k| k != key);
        if self.held_keys.is_empty() {
            self.last_poll = None;
        }
    }

    pub fn set_window_focused(&mut self, focused: bool) {
        self.window_focused = focused;
    }

    pub fn on_window_focus_changed<C>(
        &mut self,
        focused: bool,
        mut on_release: C,
    ) -> Vec<(PhysicalKey, KeyReleaseReason)>
    where
        C: FnMut(PhysicalKey, KeyReleaseReason),
    {
        self.window_focused = focused;
        if focused || self.held_keys.is_empty() {
            return Vec::new();
        }
        let released: Vec<(PhysicalKey, KeyReleaseReason)> = self
            .held_keys
            .drain(..)
            .map(|key| {
                on_release(key, KeyReleaseReason::WindowFocusLost);
                (key, KeyReleaseReason::WindowFocusLost)
            })
            .collect();
        self.last_poll = None;
        released
    }

    pub fn poll<C>(&mut self, now: Instant, on_release: C) -> Vec<(PhysicalKey, KeyReleaseReason)>
    where
        C: FnMut(PhysicalKey, KeyReleaseReason),
    {
        let focused = self.window_focused;
        self.poll_with_probe(now, focused, is_key_physical_down, on_release)
    }

    pub fn poll_with_probe<F, C>(
        &mut self,
        now: Instant,
        window_focused: bool,
        mut probe: F,
        mut on_release: C,
    ) -> Vec<(PhysicalKey, KeyReleaseReason)>
    where
        F: FnMut(PhysicalKey) -> Option<bool>,
        C: FnMut(PhysicalKey, KeyReleaseReason),
    {
        self.window_focused = window_focused;
        if self.held_keys.is_empty() {
            return Vec::new();
        }

        if !window_focused {
            return self.on_window_focus_changed(false, on_release);
        }

        if let Some(last) = self.last_poll {
            if now.saturating_duration_since(last) < self.interval {
                return Vec::new();
            }
        }
        self.last_poll = Some(now);

        let mut released = Vec::new();
        let mut idx = 0;
        while idx < self.held_keys.len() {
            let key = self.held_keys[idx];
            if probe(key) == Some(false) {
                self.held_keys.remove(idx);
                on_release(key, KeyReleaseReason::PhysicalKeyUp);
                released.push((key, KeyReleaseReason::PhysicalKeyUp));
            } else {
                idx += 1;
            }
        }
        if self.held_keys.is_empty() {
            self.last_poll = None;
        }
        released
    }

    #[must_use]
    pub fn spawn_thread<C>(interval: Duration, on_release: C) -> KeyHoldWatchdogHandle
    where
        C: Fn(PhysicalKey, KeyReleaseReason) + Send + 'static,
    {
        Self::spawn_thread_with_probe(interval, is_key_physical_down, on_release)
    }

    #[must_use]
    pub fn spawn_thread_with_probe<F, C>(
        interval: Duration,
        mut probe: F,
        on_release: C,
    ) -> KeyHoldWatchdogHandle
    where
        F: FnMut(PhysicalKey) -> Option<bool> + Send + 'static,
        C: Fn(PhysicalKey, KeyReleaseReason) + Send + 'static,
    {
        let clamped_interval = if interval.is_zero() {
            Duration::from_millis(1)
        } else {
            interval
        };
        let stop = Arc::new(AtomicBool::new(false));
        let focused = Arc::new(AtomicBool::new(true));
        let held = Arc::new(Mutex::new(Vec::<PhysicalKey>::new()));

        let stop_bg = Arc::clone(&stop);
        let focused_bg = Arc::clone(&focused);
        let held_bg = Arc::clone(&held);

        let join = thread::Builder::new()
            .name("unbound-key-watchdog".to_string())
            .spawn(move || {
                while !stop_bg.load(Ordering::Acquire) {
                    thread::sleep(clamped_interval);
                    if stop_bg.load(Ordering::Acquire) {
                        break;
                    }
                    let is_focused = focused_bg.load(Ordering::Acquire);
                    let mut to_release = Vec::new();
                    if let Ok(mut keys) = held_bg.lock() {
                        if keys.is_empty() {
                            continue;
                        }
                        if !is_focused {
                            for key in keys.drain(..) {
                                to_release.push((key, KeyReleaseReason::WindowFocusLost));
                            }
                        } else {
                            let mut idx = 0;
                            while idx < keys.len() {
                                let key = keys[idx];
                                if probe(key) == Some(false) {
                                    keys.remove(idx);
                                    to_release.push((key, KeyReleaseReason::PhysicalKeyUp));
                                } else {
                                    idx += 1;
                                }
                            }
                        }
                    }
                    for (key, reason) in to_release {
                        on_release(key, reason);
                    }
                }
            })
            .ok();

        KeyHoldWatchdogHandle {
            stop,
            focused,
            held,
            join,
        }
    }
}

pub struct KeyHoldWatchdogHandle {
    stop: Arc<AtomicBool>,
    focused: Arc<AtomicBool>,
    held: Arc<Mutex<Vec<PhysicalKey>>>,
    join: Option<JoinHandle<()>>,
}

impl core::fmt::Debug for KeyHoldWatchdogHandle {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("KeyHoldWatchdogHandle")
            .field("stopped", &self.stop.load(Ordering::Relaxed))
            .field("focused", &self.focused.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl KeyHoldWatchdogHandle {
    pub fn track_key_down(&self, key: PhysicalKey) {
        if let Ok(mut keys) = self.held.lock() {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }

    pub fn mark_key_up(&self, key: PhysicalKey) {
        if let Ok(mut keys) = self.held.lock() {
            keys.retain(|&k| k != key);
        }
    }

    pub fn set_window_focused(&self, focused: bool) {
        self.focused.store(focused, Ordering::Release);
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for KeyHoldWatchdogHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::ScreenRect;

    fn sample_monitor(x: i32, y: i32, w: u32, h: u32, scale_factor: f64) -> MonitorBounds {
        let rect = ScreenRect::new(x, y, w, h);
        MonitorBounds {
            monitor_rect: rect,
            work_area: rect,
            scale_factor,
            is_primary: x == 0 && y == 0,
        }
    }

    #[test]
    fn wrap_filter_ignores_injected_packets_and_emits_pure_deltas() {
        let mut filter = PointerWrapFilter::new();

        assert_eq!(filter.feed(RawPointerSample::hardware(100, 200)), None);
        assert_eq!(filter.last_pos(), Some((100, 200)));

        assert_eq!(
            filter.feed(RawPointerSample::hardware(115, 192)),
            Some(PointerDelta::new(15, -8))
        );

        assert_eq!(filter.feed(RawPointerSample::injected(500, 500)), None);
        assert_eq!(filter.last_pos(), Some((115, 192)));

        assert_eq!(
            filter.feed(RawPointerSample::hardware(120, 200)),
            Some(PointerDelta::new(5, 8))
        );
    }

    #[test]
    fn wrap_filter_drops_in_flight_stale_packets_and_calibrates_on_target() {
        let mut filter = PointerWrapFilter::new();
        assert_eq!(filter.feed(RawPointerSample::hardware(1910, 540)), None);

        filter.begin_wrap(1910, 540, 10, 540);
        assert_eq!(filter.pending_wrap(), Some((10, 540)));
        assert_eq!(filter.wrap_origin(), Some((1910, 540)));

        assert_eq!(filter.feed(RawPointerSample::hardware(1915, 542)), None);
        assert_eq!(filter.feed(RawPointerSample::hardware(1919, 543)), None);
        assert_eq!(filter.stale_packets_dropped(), 2);
        assert_eq!(filter.pending_wrap(), Some((10, 540)));

        assert_eq!(filter.feed(RawPointerSample::injected(10, 540)), None);
        assert_eq!(filter.pending_wrap(), None);
        assert_eq!(filter.wrap_origin(), None);
        assert_eq!(filter.last_pos(), Some((10, 540)));

        assert_eq!(
            filter.feed(RawPointerSample::hardware(18, 536)),
            Some(PointerDelta::new(8, -4))
        );
    }

    #[test]
    fn wrap_filter_handles_fast_hardware_move_right_after_wrap() {
        let mut filter = PointerWrapFilter::new().with_tolerance(2);
        assert_eq!(filter.feed(RawPointerSample::hardware(1900, 500)), None);

        filter.begin_wrap(1900, 500, 20, 500);
        assert_eq!(
            filter.feed(RawPointerSample::hardware(32, 505)),
            Some(PointerDelta::new(12, 5))
        );
        assert_eq!(filter.pending_wrap(), None);
        assert_eq!(filter.last_pos(), Some((32, 505)));
    }

    #[test]
    fn wrap_filter_self_heals_when_stale_packet_limit_exceeded() {
        let mut filter = PointerWrapFilter::new().with_max_stale_packets(2);
        assert_eq!(filter.feed(RawPointerSample::hardware(1900, 500)), None);
        filter.begin_wrap(1900, 500, 20, 500);

        assert_eq!(filter.feed(RawPointerSample::hardware(1901, 500)), None);
        assert_eq!(filter.feed(RawPointerSample::hardware(1902, 500)), None);
        assert_eq!(filter.pending_wrap(), Some((20, 500)));

        assert_eq!(filter.feed(RawPointerSample::hardware(1905, 500)), None);
        assert_eq!(filter.pending_wrap(), None);
        assert_eq!(filter.last_pos(), Some((1905, 500)));
        assert_eq!(
            filter.feed(RawPointerSample::hardware(1910, 504)),
            Some(PointerDelta::new(5, 4))
        );
    }

    #[test]
    fn dpi_logical_to_physical_conversion_handles_fractional_and_negative_monitors() {
        let m100 = sample_monitor(0, 0, 1920, 1080, 1.0);
        assert_eq!(
            logical_to_physical_cursor_pos(100.0, 200.0, &m100),
            (100, 200)
        );

        let m150 = sample_monitor(0, 0, 3840, 2160, 1.5);
        assert_eq!(
            logical_to_physical_cursor_pos(100.0, 201.0, &m150),
            (150, 302)
        );

        let m125_left = sample_monitor(-1920, 0, 1920, 1080, 1.25);
        assert_eq!(
            logical_to_physical_cursor_pos(-400.0, 80.0, &m125_left),
            (-500, 100)
        );
        assert_eq!(
            monitor_local_logical_to_physical(100.0, 80.0, &m125_left),
            (-1795, 100)
        );

        let invalid_scale = sample_monitor(0, 0, 1920, 1080, f64::NAN);
        assert_eq!(
            logical_to_physical_cursor_pos(50.4, 50.6, &invalid_scale),
            (50, 51)
        );
    }

    #[test]
    fn key_hold_watchdog_polls_at_50ms_and_releases_on_physical_key_up() {
        let mut watchdog = KeyHoldWatchdog::new();
        assert_eq!(watchdog.interval(), Duration::from_millis(50));

        watchdog.track_key_down(PhysicalKey::Space);
        watchdog.track_key_down(PhysicalKey::MouseLeft);
        assert!(watchdog.is_watching());

        let t0 = Instant::now();
        let mut events = Vec::new();
        let first = watchdog.poll_with_probe(
            t0,
            true,
            |_| Some(true),
            |key, reason| events.push((key, reason)),
        );
        assert!(first.is_empty());
        assert!(events.is_empty());

        let too_soon = watchdog.poll_with_probe(
            t0 + Duration::from_millis(30),
            true,
            |_| Some(false),
            |key, reason| events.push((key, reason)),
        );
        assert!(too_soon.is_empty());
        assert_eq!(watchdog.held_keys().len(), 2);

        let at_50ms = watchdog.poll_with_probe(
            t0 + Duration::from_millis(50),
            true,
            |key| Some(key != PhysicalKey::Space),
            |key, reason| events.push((key, reason)),
        );
        assert_eq!(
            at_50ms,
            vec![(PhysicalKey::Space, KeyReleaseReason::PhysicalKeyUp)]
        );
        assert_eq!(watchdog.held_keys(), &[PhysicalKey::MouseLeft]);
        assert_eq!(
            events,
            vec![(PhysicalKey::Space, KeyReleaseReason::PhysicalKeyUp)]
        );
    }

    #[test]
    fn key_hold_watchdog_releases_immediately_on_window_focus_loss() {
        let mut watchdog = KeyHoldWatchdog::new();
        watchdog.track_key_down(PhysicalKey::Shift);
        watchdog.track_key_down(PhysicalKey::MouseMiddle);

        let t0 = Instant::now();
        let _ = watchdog.poll_with_probe(t0, true, |_| Some(true), |_, _| {});

        let mut released = Vec::new();
        let result = watchdog.poll_with_probe(
            t0 + Duration::from_millis(5),
            false,
            |_| Some(true),
            |key, reason| released.push((key, reason)),
        );
        assert_eq!(result.len(), 2);
        assert_eq!(released, result);
        assert!(
            released
                .iter()
                .all(|(_, reason)| *reason == KeyReleaseReason::WindowFocusLost)
        );
        assert!(!watchdog.is_watching());
    }

    #[test]
    fn key_hold_watchdog_keeps_key_when_platform_probe_returns_none() {
        let mut watchdog = KeyHoldWatchdog::new();
        watchdog.track_key_down(PhysicalKey::Alt);

        let t0 = Instant::now();
        let released = watchdog.poll_with_probe(t0, true, |_| None, |_, _| {});
        assert!(released.is_empty());
        assert_eq!(watchdog.held_keys(), &[PhysicalKey::Alt]);
    }

    #[test]
    fn key_hold_watchdog_background_thread_self_heals_independently_of_ui_frames() {
        let released = Arc::new(Mutex::new(Vec::<(PhysicalKey, KeyReleaseReason)>::new()));
        let released_bg = Arc::clone(&released);
        let physical_down = Arc::new(AtomicBool::new(true));
        let physical_down_bg = Arc::clone(&physical_down);

        let mut handle = KeyHoldWatchdog::spawn_thread_with_probe(
            Duration::from_millis(10),
            move |_| Some(physical_down_bg.load(Ordering::Acquire)),
            move |key, reason| {
                if let Ok(mut guard) = released_bg.lock() {
                    guard.push((key, reason));
                }
            },
        );

        handle.track_key_down(PhysicalKey::Space);
        physical_down.store(false, Ordering::Release);

        let deadline = Instant::now() + Duration::from_millis(300);
        while Instant::now() < deadline {
            if let Ok(guard) = released.lock() {
                if !guard.is_empty() {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(5));
        }

        handle.stop();
        let guard = released.lock().expect("lock released events");
        assert_eq!(
            *guard,
            vec![(PhysicalKey::Space, KeyReleaseReason::PhysicalKeyUp)]
        );
    }

    #[test]
    fn global_pointer_tracker_accumulates_and_drains_filtered_deltas() {
        let mut tracker = GlobalPointerTracker::new();
        assert_eq!(
            tracker.feed_sample(RawPointerSample::hardware(50, 50)),
            None
        );
        assert_eq!(
            tracker.feed_sample(RawPointerSample::hardware(60, 45)),
            Some(PointerDelta::new(10, -5))
        );
        assert_eq!(
            tracker.feed_sample(RawPointerSample::from_win32_ll(
                900,
                900,
                WIN32_LLMHF_INJECTED
            )),
            None
        );
        assert_eq!(
            tracker.feed_sample(RawPointerSample::hardware(64, 50)),
            Some(PointerDelta::new(4, 5))
        );

        let drained = tracker.drain_deltas();
        assert_eq!(
            drained,
            vec![PointerDelta::new(10, -5), PointerDelta::new(4, 5)]
        );
        assert!(tracker.drain_deltas().is_empty());
    }

    #[test]
    fn physical_key_win32_vk_mapping_covers_mouse_and_modifiers() {
        assert_eq!(PhysicalKey::MouseLeft.to_win32_vk(), 0x01);
        assert_eq!(PhysicalKey::MouseRight.to_win32_vk(), 0x02);
        assert_eq!(PhysicalKey::MouseMiddle.to_win32_vk(), 0x04);
        assert_eq!(PhysicalKey::Shift.to_win32_vk(), 0x10);
        assert_eq!(PhysicalKey::Control.to_win32_vk(), 0x11);
        assert_eq!(PhysicalKey::Alt.to_win32_vk(), 0x12);
        assert_eq!(PhysicalKey::Space.to_win32_vk(), 0x20);
        assert_eq!(PhysicalKey::VirtualKey(0x41).to_win32_vk(), 0x41);
    }
}
