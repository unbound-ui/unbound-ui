//! 按需启停的操作系统壁纸与虚拟桌面变更监听控制器（事件驱动、零轮询）。
//!
//! Windows 端使用单条轻量后台线程配合 `WaitForMultipleObjects` + `RegNotifyChangeKeyValue`
//! 阻塞等待注册表内核事件（空载 0% CPU、零定时器唤醒），并内置 150ms 尾沿防抖合并：
//!
//! 1. `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops`（含子键，
//!    捕获 `CurrentVirtualDesktop` 切换与 `Desktops\{GUID}\Wallpaper` 变更）；
//! 2. `HKCU\Control Panel\Desktop`（捕获 `WallPaper` / `TranscodedImageCache` 变更，
//!    兜底 Windows Spotlight 与幻灯片静默换壁纸）；
//! 3. `HKCU\Control Panel\Colors`（捕获系统纯色桌面背景 `Background` 变更）。
//!
//! 非 Windows 平台提供同名轻量桩实现，保证跨平台 API 一致与零额外开销。

use std::sync::Arc;
use std::time::Duration;

/// 注册表事件合并防抖窗口（毫秒）。
pub const DEFAULT_DEBOUNCE_MS: u32 = 150;

/// 后台壁纸监听器上报的事件类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WallpaperWatchEvent {
    /// 系统桌面壁纸文件、纯色背景或缓存键发生变更。
    WallpaperChanged,
    /// 当前虚拟桌面切换或其独立壁纸键发生变更。
    VirtualDesktopChanged,
}

/// Windows 注册表监听键规格（纯逻辑声明，供后台监听线程与跨平台单测共用）。
#[cfg(any(target_os = "windows", test))]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct WatchedRegistrySpec {
    /// 相对 `HKCU` 的子键路径。
    pub(crate) subkey: &'static str,
    /// 是否递归监听子键变更。
    pub(crate) watch_subtree: bool,
    /// 变更后上报的事件类型。
    pub(crate) kind: WallpaperWatchEvent,
}

/// Windows 下 `WallpaperWatcher` 监听的 `HKCU` 注册表键清单。
#[cfg(any(target_os = "windows", test))]
pub(crate) const WATCHED_REGISTRY_SPECS: &[WatchedRegistrySpec] = &[
    WatchedRegistrySpec {
        subkey: "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VirtualDesktops",
        watch_subtree: true,
        kind: WallpaperWatchEvent::VirtualDesktopChanged,
    },
    WatchedRegistrySpec {
        subkey: "Control Panel\\Desktop",
        watch_subtree: false,
        kind: WallpaperWatchEvent::WallpaperChanged,
    },
    WatchedRegistrySpec {
        subkey: "Control Panel\\Colors",
        watch_subtree: false,
        kind: WallpaperWatchEvent::WallpaperChanged,
    },
];

/// 尾沿防抖合流状态机（纯逻辑接缝，供跨平台单元测试与 Windows 线程共用）。
#[cfg(any(target_os = "windows", test))]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DebounceCoalescer {
    pending_wallpaper: bool,
    pending_virtual_desktop: bool,
}

#[cfg(any(target_os = "windows", test))]
impl DebounceCoalescer {
    /// 记录一次到达的底层事件。
    pub(crate) fn record(&mut self, event: WallpaperWatchEvent) {
        match event {
            WallpaperWatchEvent::WallpaperChanged => self.pending_wallpaper = true,
            WallpaperWatchEvent::VirtualDesktopChanged => self.pending_virtual_desktop = true,
        }
    }

    /// 是否存在尚未刷出的合并事件。
    #[must_use]
    pub(crate) const fn has_pending(&self) -> bool {
        self.pending_wallpaper || self.pending_virtual_desktop
    }

    /// 按当前挂起状态计算 `WaitForMultipleObjects` 等待超时（毫秒）：
    /// 有挂起事件时返回防抖窗口，空载时返回 `None`（无限期阻塞等待）。
    #[must_use]
    pub(crate) const fn next_timeout_ms(&self, debounce_ms: u32) -> Option<u32> {
        if self.has_pending() {
            Some(debounce_ms)
        } else {
            None
        }
    }

    /// 刷出本轮合并后的事件列表并清空挂起标记。
    pub(crate) fn flush(&mut self) -> Vec<WallpaperWatchEvent> {
        let mut out = Vec::new();
        if self.pending_virtual_desktop {
            self.pending_virtual_desktop = false;
            out.push(WallpaperWatchEvent::VirtualDesktopChanged);
        }
        if self.pending_wallpaper {
            self.pending_wallpaper = false;
            out.push(WallpaperWatchEvent::WallpaperChanged);
        }
        out
    }
}

/// 壁纸与虚拟桌面注册表监听控制器（支持按需启动与幂等停止）。
pub struct WallpaperWatcher {
    #[cfg(target_os = "windows")]
    inner: Option<win32_impl::ActiveWatcher>,
    #[cfg(not(target_os = "windows"))]
    active: bool,
}

impl Default for WallpaperWatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for WallpaperWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WallpaperWatcher")
            .field("active", &self.is_active())
            .finish()
    }
}

impl WallpaperWatcher {
    /// 创建尚未启动的监听器实例。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            #[cfg(target_os = "windows")]
            inner: None,
            #[cfg(not(target_os = "windows"))]
            active: false,
        }
    }

    /// 以默认 150ms 防抖窗口启动后台监听；若已在运行则先停止旧线程再重启。
    pub fn start<F>(&mut self, callback: F) -> bool
    where
        F: Fn(WallpaperWatchEvent) + Send + Sync + 'static,
    {
        self.start_with_debounce(
            Duration::from_millis(u64::from(DEFAULT_DEBOUNCE_MS)),
            callback,
        )
    }

    /// 以指定防抖窗口启动后台监听。
    ///
    /// 返回 `true` 表示后台事件线程已启动；非 Windows 平台返回 `false`（轻量无操作桩）。
    pub fn start_with_debounce<F>(&mut self, debounce: Duration, callback: F) -> bool
    where
        F: Fn(WallpaperWatchEvent) + Send + Sync + 'static,
    {
        self.stop();
        #[cfg(target_os = "windows")]
        {
            let debounce_ms = debounce.as_millis().clamp(1, u128::from(u32::MAX - 1)) as u32;
            match win32_impl::ActiveWatcher::spawn(debounce_ms, Arc::new(callback)) {
                Some(active) => {
                    self.inner = Some(active);
                    true
                }
                None => false,
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (debounce, Arc::new(callback));
            self.active = false;
            false
        }
    }

    /// 停止后台监听并回收内核句柄与线程（幂等）。
    pub fn stop(&mut self) {
        #[cfg(target_os = "windows")]
        {
            if let Some(active) = self.inner.take() {
                active.shutdown();
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.active = false;
        }
    }

    /// 监听器当前是否处于活跃运行状态。
    #[must_use]
    pub fn is_active(&self) -> bool {
        #[cfg(target_os = "windows")]
        {
            self.inner.is_some()
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.active
        }
    }
}

impl Drop for WallpaperWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(target_os = "windows")]
mod win32_impl {
    use std::sync::Arc;
    use std::thread::{self, JoinHandle};

    use ::windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use ::windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME,
        RegCloseKey, RegNotifyChangeKeyValue, RegOpenKeyExW,
    };
    use ::windows::Win32::System::Threading::{
        CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects,
    };
    use ::windows::core::{HSTRING, PCWSTR};

    use super::{DebounceCoalescer, WATCHED_REGISTRY_SPECS, WallpaperWatchEvent};

    /// 跨线程传递 Win32 内核事件句柄的安全封装（由 `ActiveWatcher` 保证关闭顺序）。
    #[derive(Copy, Clone)]
    struct SendHandle(HANDLE);

    // SAFETY: Win32 Event HANDLE 可跨线程调用 `SetEvent` / `WaitForMultipleObjects` / `CloseHandle`。
    unsafe impl Send for SendHandle {}
    // SAFETY: 同上。
    unsafe impl Sync for SendHandle {}

    pub(super) struct ActiveWatcher {
        stop_event: SendHandle,
        join: Option<JoinHandle<()>>,
    }

    impl ActiveWatcher {
        pub(super) fn spawn(
            debounce_ms: u32,
            callback: Arc<dyn Fn(WallpaperWatchEvent) + Send + Sync>,
        ) -> Option<Self> {
            // SAFETY: 创建匿名手动重置事件，用于通知后台线程立即退出。
            let stop_event = unsafe { CreateEventW(None, true, false, None) }.ok()?;
            let worker_stop = SendHandle(stop_event);

            let join = thread::Builder::new()
                .name("unbound-wallpaper-watch".to_owned())
                .spawn(move || {
                    // Force capturing SendHandle as a whole instead of disjointly capturing *mut c_void.
                    let worker_stop = worker_stop;
                    watch_loop(worker_stop.0, debounce_ms, &*callback);
                })
                .ok();

            let Some(join) = join else {
                // SAFETY: 线程启动失败时立即回收已创建的事件句柄。
                let _ = unsafe { CloseHandle(stop_event) };
                return None;
            };

            Some(Self {
                stop_event: SendHandle(stop_event),
                join: Some(join),
            })
        }

        pub(super) fn shutdown(mut self) {
            // SAFETY: 置位退出事件唤醒阻塞中的 `WaitForMultipleObjects`。
            let _ = unsafe { SetEvent(self.stop_event.0) };
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
            // SAFETY: 工作线程已退出，不再访问 `stop_event`，可安全关闭句柄。
            let _ = unsafe { CloseHandle(self.stop_event.0) };
        }
    }

    struct WatchedKey {
        hkey: HKEY,
        event: HANDLE,
        watch_subtree: bool,
        kind: WallpaperWatchEvent,
    }

    impl WatchedKey {
        fn open(path: &str, watch_subtree: bool, kind: WallpaperWatchEvent) -> Option<Self> {
            let path_w = HSTRING::from(path);
            let mut hkey = HKEY::default();
            // SAFETY: `path_w` 为有效的 NUL 结尾 UTF-16 字符串，`KEY_NOTIFY` 仅请求变更通知权限。
            let status = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(path_w.as_ptr()),
                    Some(0),
                    KEY_NOTIFY,
                    &raw mut hkey,
                )
            };
            if status.is_err() {
                return None;
            }
            // SAFETY: 创建自动重置事件，每次触发唤醒后自动归零。
            let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else {
                // SAFETY: 回滚已打开的注册表键句柄。
                let _ = unsafe { RegCloseKey(hkey) };
                return None;
            };
            let key = Self {
                hkey,
                event,
                watch_subtree,
                kind,
            };
            if !key.arm() {
                drop(key);
                return None;
            }
            Some(key)
        }

        fn arm(&self) -> bool {
            let filter = REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME;
            // SAFETY: `hkey` 与 `event` 均由本结构体持有且有效，异步通知写入 `event`。
            let status = unsafe {
                RegNotifyChangeKeyValue(
                    self.hkey,
                    self.watch_subtree,
                    filter,
                    Some(self.event),
                    true,
                )
            };
            status.is_ok()
        }
    }

    impl Drop for WatchedKey {
        fn drop(&mut self) {
            // SAFETY: 结构体析构时关闭事件与注册表键句柄。
            let _ = unsafe { CloseHandle(self.event) };
            let _ = unsafe { RegCloseKey(self.hkey) };
        }
    }

    fn watch_loop(
        stop_event: HANDLE,
        debounce_ms: u32,
        callback: &(dyn Fn(WallpaperWatchEvent) + Send + Sync),
    ) {
        let mut keys = Vec::with_capacity(WATCHED_REGISTRY_SPECS.len());
        for spec in WATCHED_REGISTRY_SPECS {
            if let Some(watched) = WatchedKey::open(spec.subkey, spec.watch_subtree, spec.kind) {
                keys.push(watched);
            }
        }
        if keys.is_empty() {
            return;
        }

        let mut handles = Vec::with_capacity(1 + keys.len());
        handles.push(stop_event);
        for key in &keys {
            handles.push(key.event);
        }

        let mut coalescer = DebounceCoalescer::default();
        loop {
            let timeout = coalescer.next_timeout_ms(debounce_ms).unwrap_or(INFINITE);
            // SAFETY: `handles` 中所有句柄在循环生命周期内有效（`stop_event` 在线程退出后才关闭）。
            let wait = unsafe { WaitForMultipleObjects(&handles, false, timeout) };
            if wait == WAIT_OBJECT_0 {
                break;
            }
            if wait == WAIT_TIMEOUT {
                for ev in coalescer.flush() {
                    callback(ev);
                }
                continue;
            }
            let base = WAIT_OBJECT_0.0;
            if wait.0 > base {
                let idx = (wait.0 - base - 1) as usize;
                if let Some(key) = keys.get(idx) {
                    coalescer.record(key.kind);
                    let _ = key.arm();
                    continue;
                }
            }
            // 发生未知等待错误时退出循环，避免空转。
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalescer_deduplicates_burst_events_and_respects_timeout() {
        let mut coalescer = DebounceCoalescer::default();
        assert!(!coalescer.has_pending());
        assert_eq!(coalescer.next_timeout_ms(DEFAULT_DEBOUNCE_MS), None);

        coalescer.record(WallpaperWatchEvent::WallpaperChanged);
        coalescer.record(WallpaperWatchEvent::WallpaperChanged);
        coalescer.record(WallpaperWatchEvent::VirtualDesktopChanged);
        assert!(coalescer.has_pending());
        assert_eq!(
            coalescer.next_timeout_ms(DEFAULT_DEBOUNCE_MS),
            Some(DEFAULT_DEBOUNCE_MS)
        );

        let flushed = coalescer.flush();
        assert_eq!(
            flushed,
            vec![
                WallpaperWatchEvent::VirtualDesktopChanged,
                WallpaperWatchEvent::WallpaperChanged,
            ]
        );
        assert!(!coalescer.has_pending());
        assert_eq!(coalescer.next_timeout_ms(DEFAULT_DEBOUNCE_MS), None);
    }

    #[test]
    fn watcher_lifecycle_is_idempotent_on_non_windows() {
        let mut watcher = WallpaperWatcher::new();
        assert!(!watcher.is_active());
        watcher.stop();
        assert!(!watcher.is_active());
        #[cfg(not(target_os = "windows"))]
        {
            assert!(!watcher.start(|_| {}));
            assert!(!watcher.is_active());
            watcher.stop();
        }
    }

    #[test]
    fn watched_registry_specs_cover_virtual_desktops_wallpaper_and_solid_colors() {
        assert_eq!(WATCHED_REGISTRY_SPECS.len(), 3);
        assert!(WATCHED_REGISTRY_SPECS.contains(&WatchedRegistrySpec {
            subkey: "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VirtualDesktops",
            watch_subtree: true,
            kind: WallpaperWatchEvent::VirtualDesktopChanged,
        }));
        assert!(WATCHED_REGISTRY_SPECS.contains(&WatchedRegistrySpec {
            subkey: "Control Panel\\Desktop",
            watch_subtree: false,
            kind: WallpaperWatchEvent::WallpaperChanged,
        }));
        assert!(WATCHED_REGISTRY_SPECS.contains(&WatchedRegistrySpec {
            subkey: "Control Panel\\Colors",
            watch_subtree: false,
            kind: WallpaperWatchEvent::WallpaperChanged,
        }));
    }
}
