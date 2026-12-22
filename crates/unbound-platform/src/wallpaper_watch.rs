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

    #[test]
    fn parse_file_uri_strips_scheme_and_decodes_percent_sequences() {
        assert_eq!(
            parse_file_uri("file:///home/user/My%20Wallpaper.png"),
            Some(std::path::PathBuf::from("/home/user/My Wallpaper.png"))
        );
        assert_eq!(
            parse_file_uri("file://localhost/usr/share/backgrounds/bg.jpg"),
            Some(std::path::PathBuf::from("/usr/share/backgrounds/bg.jpg"))
        );
        assert_eq!(
            parse_file_uri("/var/wallpapers/plain.png"),
            Some(std::path::PathBuf::from("/var/wallpapers/plain.png"))
        );
        assert_eq!(parse_file_uri("   "), None);
        assert_eq!(parse_file_uri("''"), None);
        assert_eq!(parse_file_uri("none"), None);
    }

    #[test]
    fn parse_gsettings_output_handles_quoted_uris_and_empty_values() {
        assert_eq!(
            parse_gsettings_wallpaper_output("'file:///usr/share/backgrounds/warty%20final.png'\n"),
            Some(std::path::PathBuf::from(
                "/usr/share/backgrounds/warty final.png"
            ))
        );
        assert_eq!(
            parse_gsettings_wallpaper_output("\"file:///home/a/pic.jpg\""),
            Some(std::path::PathBuf::from("/home/a/pic.jpg"))
        );
        assert_eq!(parse_gsettings_wallpaper_output("''"), None);
        assert_eq!(parse_gsettings_wallpaper_output(""), None);
    }

    #[test]
    fn parse_kde_appletsrc_extracts_wallpaper_image_path() {
        let sample = r#"
[Containments][1]
plugin=org.kde.plasma.folder

[Containments][1][Wallpaper][org.kde.image][General]
Image=file:///home/kde/Pictures/wall%20paper.jpg
SlidePaths=/usr/share/wallpapers/
"#;
        assert_eq!(
            parse_kde_wallpaper_appletsrc(sample),
            Some(std::path::PathBuf::from(
                "/home/kde/Pictures/wall paper.jpg"
            ))
        );
        let empty = "[Containments][1][Wallpaper][org.kde.image][General]\nImage=\n";
        assert_eq!(parse_kde_wallpaper_appletsrc(empty), None);
    }

    #[test]
    fn parse_osascript_output_handles_missing_value_and_path() {
        assert_eq!(
            parse_osascript_wallpaper_output("/System/Library/Desktop Pictures/Sonoma.heic\n"),
            Some(std::path::PathBuf::from(
                "/System/Library/Desktop Pictures/Sonoma.heic"
            ))
        );
        assert_eq!(parse_osascript_wallpaper_output("missing value\n"), None);
        assert_eq!(parse_osascript_wallpaper_output(""), None);
    }
}

/// 解析 `file://` URI 或本地路径字符串（自动剥离外层引号、解码 `%XX` 字节序列）。
#[cfg(any(not(target_os = "windows"), test))]
pub(crate) fn parse_file_uri(raw: &str) -> Option<std::path::PathBuf> {
    let trimmed = raw
        .trim()
        .trim_matches('\'')
        .trim_matches('"')
        .trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return None;
    }
    let body = if let Some(rest) = trimmed.strip_prefix("file://") {
        rest.strip_prefix("localhost").unwrap_or(rest)
    } else {
        trimmed
    };
    if body.is_empty() {
        return None;
    }
    let decoded = percent_decode_utf8(body)?;
    if decoded.is_empty() {
        None
    } else {
        Some(std::path::PathBuf::from(decoded))
    }
}

#[cfg(any(not(target_os = "windows"), test))]
fn percent_decode_utf8(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = hex_nibble(bytes[i + 1]);
            let lo = hex_nibble(bytes[i + 2]);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

#[cfg(any(not(target_os = "windows"), test))]
const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// 解析 GNOME `gsettings get org.gnome.desktop.background picture-uri*` 输出。
#[cfg(any(
    all(unix, not(target_os = "macos"), not(target_os = "android")),
    test
))]
pub(crate) fn parse_gsettings_wallpaper_output(stdout: &str) -> Option<std::path::PathBuf> {
    parse_file_uri(stdout)
}

/// 解析 KDE Plasma `plasma-org.kde.plasma.desktop-appletsrc` 配置中的 `Image=` 项。
#[cfg(any(
    all(unix, not(target_os = "macos"), not(target_os = "android")),
    test
))]
pub(crate) fn parse_kde_wallpaper_appletsrc(content: &str) -> Option<std::path::PathBuf> {
    let mut in_wallpaper_section = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_wallpaper_section =
                trimmed.contains("[Wallpaper]") && trimmed.contains("org.kde.image");
            continue;
        }
        if in_wallpaper_section && let Some(val) = trimmed.strip_prefix("Image=") {
            if let Some(path) = parse_file_uri(val) {
                return Some(path);
            }
        }
    }
    None
}

/// 解析 macOS `osascript` 返回的桌面壁纸路径。
#[cfg(any(target_os = "macos", test))]
pub(crate) fn parse_osascript_wallpaper_output(stdout: &str) -> Option<std::path::PathBuf> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("missing value") {
        return None;
    }
    Some(std::path::PathBuf::from(trimmed))
}

/// 只读解析当前操作系统桌面壁纸文件路径。
///
/// - **Windows**：优先 `SystemParametersInfoW(SPI_GETDESKWALLPAPER)`，
///   回退 `HKCU\Control Panel\Desktop\WallPaper` 与 `%APPDATA%\Microsoft\Windows\Themes\TranscodedWallpaper`。
/// - **macOS**：通过 `osascript` 只读查询当前桌面壁纸路径。
/// - **Linux**：依次尝试 GNOME `gsettings`（`picture-uri-dark` / `picture-uri`）、
///   KDE `plasma-org.kde.plasma.desktop-appletsrc` 与常见用户壁纸路径回退。
///
/// 仅执行只读查询，绝不修改系统设置或覆盖用户配置；失败或无桌面环境时返回 `None`。
#[must_use]
pub fn resolve_desktop_wallpaper_path() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "windows")]
    {
        resolve_windows_wallpaper()
    }
    #[cfg(target_os = "macos")]
    {
        resolve_macos_wallpaper()
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        resolve_linux_wallpaper()
    }
    #[cfg(not(any(
        target_os = "windows",
        target_os = "macos",
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        None
    }
}

#[cfg(target_os = "windows")]
fn resolve_windows_wallpaper() -> Option<std::path::PathBuf> {
    use ::windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW,
        RegQueryValueExW,
    };
    use ::windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    use ::windows::core::{HSTRING, PCWSTR};

    // 1. 优先调用 SystemParametersInfoW(SPI_GETDESKWALLPAPER)。
    let mut buf = vec![0u16; 1024];
    // SAFETY: `buf` 为可写 UTF-16 缓冲区，长度显式传入，无越界风险。
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if ok.is_ok() {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let path_str = String::from_utf16_lossy(&buf[..len]);
        let trimmed = path_str.trim();
        if !trimmed.is_empty() {
            let p = std::path::PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }

    // 2. 回退读取 HKCU\Control Panel\Desktop\WallPaper。
    let subkey = HSTRING::from("Control Panel\\Desktop");
    let value_name = HSTRING::from("WallPaper");
    let mut hkey = HKEY::default();
    // SAFETY: 只读打开当前用户桌面配置注册表键。
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &raw mut hkey,
        )
    }
    .is_ok()
    {
        let mut reg_buf = vec![0u8; 2048];
        let mut reg_len = reg_buf.len() as u32;
        let mut reg_type = REG_VALUE_TYPE(0);
        // SAFETY: `hkey` 有效，`reg_buf` 与 `reg_len` 匹配。
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(value_name.as_ptr()),
                None,
                Some(&raw mut reg_type),
                Some(reg_buf.as_mut_ptr()),
                Some(&raw mut reg_len),
            )
        };
        // SAFETY: 查询结束后立即关闭注册表句柄。
        let _ = unsafe { RegCloseKey(hkey) };
        if status.is_ok() && reg_len >= 2 {
            let words = (reg_len as usize) / 2;
            let u16s: Vec<u16> = reg_buf[..words * 2]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let len = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
            let path_str = String::from_utf16_lossy(&u16s[..len]);
            let trimmed = path_str.trim();
            if !trimmed.is_empty() {
                let p = std::path::PathBuf::from(trimmed);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }

    // 3. 回退 TranscodedWallpaper 缓存文件。
    if let Ok(appdata) = std::env::var("APPDATA") {
        let transcoded = std::path::PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Themes")
            .join("TranscodedWallpaper");
        if transcoded.is_file() {
            return Some(transcoded);
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn resolve_macos_wallpaper() -> Option<std::path::PathBuf> {
    let output = std::process::Command::new("osascript")
        .args([
            "-e",
            "tell application \"System Events\" to get picture of current desktop",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let path = parse_osascript_wallpaper_output(&stdout)?;
    path.is_file().then_some(path)
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
fn resolve_linux_wallpaper() -> Option<std::path::PathBuf> {
    // 1. GNOME gsettings（优先深色主题 URI，其次默认 URI）。
    for key in ["picture-uri-dark", "picture-uri"] {
        if let Ok(output) = std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.background", key])
            .output()
            && output.status.success()
        {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if let Some(path) = parse_gsettings_wallpaper_output(&stdout)
                && path.is_file()
            {
                return Some(path);
            }
        }
    }

    // 2. KDE Plasma appletsrc 配置。
    if let Ok(home) = std::env::var("HOME") {
        let home_path = std::path::PathBuf::from(&home);
        let kde_rc = home_path
            .join(".config")
            .join("plasma-org.kde.plasma.desktop-appletsrc");
        if let Ok(content) = std::fs::read_to_string(kde_rc)
            && let Some(path) = parse_kde_wallpaper_appletsrc(&content)
            && path.is_file()
        {
            return Some(path);
        }

        // 3. 常见桌面壁纸路径回退。
        for rel in [
            ".config/wallpaper",
            ".config/wallpaper.jpg",
            ".config/wallpaper.png",
            ".local/share/backgrounds/default.jpg",
            ".local/share/backgrounds/default.png",
        ] {
            let candidate = home_path.join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
