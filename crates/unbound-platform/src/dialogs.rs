//! 原生操作系统文件与文件夹对话框。
//!
//! * **Windows**：基于官方 `windows = "0.62.2"` crate 的 COM `IFileOpenDialog` / `IFileSaveDialog`
//!   提供现代 Explorer 风格的文件打开、多文件选择、单/多文件夹选择（`FOS_PICKFOLDERS`）
//!   与文件保存对话框，彻底避免旧版 `OPENFILENAMEW` 缓冲区截断与回退文件选框问题；
//! * **Linux**：通过 `xdg-desktop-portal` `FileChooser` 发起原生文件与目录选择；
//! * **测试桩**：支持单路径（`set_mock_dialog_path`）与多路径（`set_mock_dialog_paths`）注入，
//!   便于自动化测试与无头验收。

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// 文件打开/保存及文件夹选择对话框的配置选项。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileDialogConfig {
    /// 对话框显示的窗口标题。
    pub title: Option<String>,
    /// 打开时的初始目录。
    pub initial_dir: Option<PathBuf>,
    /// 保存对话框预填的默认文件名。
    pub default_name: Option<String>,
    /// `(显示名称, 通配模式)` 过滤器对，例如 `("PNG Image (*.png)", "*.png")`。
    pub filters: Vec<(String, String)>,
    /// 是否允许选择多个文件或文件夹（适用于打开文件与选择文件夹对话框）。
    pub multi_select: bool,
}

impl FileDialogConfig {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    #[must_use]
    pub fn initial_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.initial_dir = Some(dir.into());
        self
    }

    #[must_use]
    pub fn default_name(mut self, name: impl Into<String>) -> Self {
        self.default_name = Some(name.into());
        self
    }

    #[must_use]
    pub fn filter(mut self, name: impl Into<String>, pattern: impl Into<String>) -> Self {
        self.filters.push((name.into(), pattern.into()));
        self
    }

    #[must_use]
    pub fn multi_select(mut self, multi: bool) -> Self {
        self.multi_select = multi;
        self
    }
}

/// 规整文件对话框的 `(名称, 模式)` 过滤器列表。
///
/// * 过滤掉名称或模式为空白的条目；
/// * 将空格/逗号分隔的通配模式统一规整为 Windows `COMDLG_FILTERSPEC` 所需的分号分隔格式；
/// * 当过滤后列表为空时自动补全 `("All Files (*.*)", "*.*")`。
#[cfg(any(windows, test))]
#[must_use]
fn normalize_filter_specs(filters: &[(String, String)]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (name, pattern) in filters {
        let trimmed_name = name.trim();
        let normalized_pat: Vec<&str> = pattern
            .split([';', ',', ' '])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !trimmed_name.is_empty() && !normalized_pat.is_empty() {
            out.push((trimmed_name.to_owned(), normalized_pat.join(";")));
        }
    }
    if out.is_empty() {
        out.push(("All Files (*.*)".to_owned(), "*.*".to_owned()));
    }
    out
}

/// 从保存对话框默认文件名或首个过滤器推导不带前导点的默认扩展名（供 `SetDefaultExtension` 使用）。
#[cfg(any(windows, test))]
#[must_use]
fn infer_default_extension(
    default_name: Option<&str>,
    filters: &[(String, String)],
) -> Option<String> {
    if let Some(name) = default_name {
        if let Some(ext) = std::path::Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
        {
            let trimmed = ext.trim().trim_start_matches('.');
            if !trimmed.is_empty() && !trimmed.contains('*') && !trimmed.contains('?') {
                return Some(trimmed.to_owned());
            }
        }
    }
    for (_, pat) in filters {
        for token in pat.split([';', ',', ' ']).map(str::trim) {
            if let Some(ext) = token.strip_prefix("*.") {
                if !ext.is_empty() && !ext.contains('*') && !ext.contains('?') {
                    return Some(ext.to_owned());
                }
            }
        }
    }
    None
}

#[cfg(windows)]
mod win32 {
    use super::*;
    use ::windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use ::windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use ::windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use ::windows::Win32::UI::Shell::{
        FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
        FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog,
        IFileDialog, IFileOpenDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName,
        SIGDN_FILESYSPATH,
    };
    use ::windows::core::PCWSTR;
    use core::ffi::c_void;

    struct ComScope {
        should_uninitialize: bool,
    }

    impl ComScope {
        fn enter() -> Option<Self> {
            // SAFETY: 按微软官方文档在当前线程以 STA 模式初始化 COM；若线程已用其他模型初始化则安全复用。
            let hr =
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
            if hr == S_OK || hr == S_FALSE {
                Some(Self {
                    should_uninitialize: true,
                })
            } else if hr == RPC_E_CHANGED_MODE {
                Some(Self {
                    should_uninitialize: false,
                })
            } else {
                None
            }
        }
    }

    impl Drop for ComScope {
        fn drop(&mut self) {
            if self.should_uninitialize {
                // SAFETY: 仅在与本作用域内成功的 `CoInitializeEx` 配对时释放 COM。
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    fn shell_item_to_path(item: &IShellItem) -> Option<PathBuf> {
        // SAFETY: `item` 为有效 COM 接口指针；返回的 `PWSTR` 由 `CoTaskMemFree` 负责释放。
        let pwstr = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
        let path_str = unsafe { pwstr.to_string() }.ok();
        // SAFETY: `pwstr` 由 `IShellItem::GetDisplayName` 通过 COM 任务分配器分配。
        unsafe {
            CoTaskMemFree(Some(pwstr.0.cast::<c_void>()));
        }
        path_str.filter(|s| !s.is_empty()).map(PathBuf::from)
    }

    fn apply_common_config(dialog: &IFileDialog, config: &FileDialogConfig, pick_folders: bool) {
        if let Some(title) = &config.title {
            let title_w = encode_utf16_nul_sanitized(title);
            // SAFETY: `title_w` 以 NUL 结尾且在本调用返回前保持有效。
            let _ = unsafe { dialog.SetTitle(PCWSTR(title_w.as_ptr())) };
        }
        if let Some(dir) = &config.initial_dir {
            if dir.exists() {
                if let Some(dir_str) = dir.to_str() {
                    let dir_w = encode_utf16_nul_sanitized(dir_str);
                    // SAFETY: `dir_w` 以 NUL 结尾且在本调用返回前保持有效。
                    if let Ok(folder_item) = unsafe {
                        SHCreateItemFromParsingName::<_, _, IShellItem>(
                            PCWSTR(dir_w.as_ptr()),
                            None,
                        )
                    } {
                        // SAFETY: `folder_item` 为有效的 `IShellItem` 接口。
                        let _ = unsafe { dialog.SetFolder(&folder_item) };
                    }
                }
            }
        }
        if !pick_folders {
            let normalized = normalize_filter_specs(&config.filters);
            let wide_pairs: Vec<(Vec<u16>, Vec<u16>)> = normalized
                .iter()
                .map(|(name, pat)| {
                    (
                        encode_utf16_nul_sanitized(name),
                        encode_utf16_nul_sanitized(pat),
                    )
                })
                .collect();
            let specs: Vec<COMDLG_FILTERSPEC> = wide_pairs
                .iter()
                .map(|(name_w, pat_w)| COMDLG_FILTERSPEC {
                    pszName: PCWSTR(name_w.as_ptr()),
                    pszSpec: PCWSTR(pat_w.as_ptr()),
                })
                .collect();
            // SAFETY: `wide_pairs` 在 `SetFileTypes` 同步调用期间全程存活，指针有效。
            let _ = unsafe { dialog.SetFileTypes(&specs) };
            // SAFETY: `SetFileTypeIndex` 接受 1-based 合法索引。
            let _ = unsafe { dialog.SetFileTypeIndex(1) };
        }
    }

    pub fn pick_open(config: &FileDialogConfig, pick_folders: bool) -> Vec<PathBuf> {
        let Some(_com) = ComScope::enter() else {
            return Vec::new();
        };
        // SAFETY: COM 已在本线程初始化，创建系统标准 `FileOpenDialog` 对象。
        let dialog: IFileOpenDialog =
            match unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL) } {
                Ok(d) => d,
                Err(_) => return Vec::new(),
            };

        let base_dialog: IFileDialog = dialog.clone().into();
        apply_common_config(&base_dialog, config, pick_folders);

        // SAFETY: 读取并叠加标准对话框标志位。
        if let Ok(mut opts) = unsafe { dialog.GetOptions() } {
            opts |= FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR;
            if pick_folders {
                opts |= FOS_PICKFOLDERS;
            } else {
                opts |= FOS_FILEMUSTEXIST;
            }
            if config.multi_select {
                opts |= FOS_ALLOWMULTISELECT;
            }
            // SAFETY: `opts` 为合法 `FILEOPENDIALOGOPTIONS` 组合。
            let _ = unsafe { dialog.SetOptions(opts) };
        }

        // SAFETY: `Show(None)` 弹出顶层原生模态对话框，用户取消时返回 Err。
        if unsafe { dialog.Show(None) }.is_err() {
            return Vec::new();
        }

        let mut results = Vec::new();
        // SAFETY: `Show` 成功后读取结果集 `IShellItemArray`。
        if let Ok(items) = unsafe { dialog.GetResults() } {
            // SAFETY: 查询选中项总数并逐一解析本地文件系统路径。
            if let Ok(count) = unsafe { items.GetCount() } {
                for idx in 0..count {
                    // SAFETY: `idx < count` 边界合法。
                    if let Ok(item) = unsafe { items.GetItemAt(idx) } {
                        if let Some(path) = shell_item_to_path(&item) {
                            results.push(path);
                        }
                    }
                }
            }
        }
        results
    }

    pub fn pick_save(config: &FileDialogConfig) -> Option<PathBuf> {
        let _com = ComScope::enter()?;
        // SAFETY: COM 已在本线程初始化，创建系统标准 `FileSaveDialog` 对象。
        let dialog: IFileSaveDialog =
            unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL) }.ok()?;

        let base_dialog: IFileDialog = dialog.clone().into();
        apply_common_config(&base_dialog, config, false);

        if let Some(default_name) = &config.default_name {
            let name_w = encode_utf16_nul_sanitized(default_name);
            // SAFETY: `name_w` 以 NUL 结尾且在本调用期间存活。
            let _ = unsafe { dialog.SetFileName(PCWSTR(name_w.as_ptr())) };
        }
        if let Some(ext) = infer_default_extension(config.default_name.as_deref(), &config.filters)
        {
            let ext_w = encode_utf16_nul_sanitized(&ext);
            // SAFETY: `ext_w` 以 NUL 结尾且在本调用期间存活。
            let _ = unsafe { dialog.SetDefaultExtension(PCWSTR(ext_w.as_ptr())) };
        }

        // SAFETY: 读取并叠加标准保存对话框标志位。
        if let Ok(mut opts) = unsafe { dialog.GetOptions() } {
            opts |= FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_OVERWRITEPROMPT | FOS_NOCHANGEDIR;
            // SAFETY: `opts` 为合法 `FILEOPENDIALOGOPTIONS` 组合。
            let _ = unsafe { dialog.SetOptions(opts) };
        }

        // SAFETY: `Show(None)` 弹出顶层原生模态保存对话框。
        if unsafe { dialog.Show(None) }.is_err() {
            return None;
        }
        // SAFETY: `Show` 成功后读取唯一保存目标项。
        let item = unsafe { dialog.GetResult() }.ok()?;
        shell_item_to_path(&item)
    }
}

/// 同步打开单文件选择对话框。
#[must_use]
pub fn open_file(config: FileDialogConfig) -> Option<PathBuf> {
    if let Some(mock) = peek_mock_paths() {
        return mock.into_iter().next();
    }
    #[cfg(windows)]
    {
        let mut cfg = config;
        cfg.multi_select = false;
        win32::pick_open(&cfg, false).into_iter().next()
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        let mut cfg = config;
        cfg.multi_select = false;
        crate::linux_dbus::portal_open_files(&cfg)
            .into_iter()
            .next()
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        let _ = config;
        None
    }
}

/// 同步打开多文件选择对话框。
#[must_use]
pub fn open_files(config: FileDialogConfig) -> Vec<PathBuf> {
    if let Some(mock) = peek_mock_paths() {
        return mock;
    }
    #[cfg(windows)]
    {
        let mut cfg = config;
        cfg.multi_select = true;
        win32::pick_open(&cfg, false)
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        let mut cfg = config;
        cfg.multi_select = true;
        crate::linux_dbus::portal_open_files(&cfg)
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        let _ = config;
        Vec::new()
    }
}

/// 同步打开保存文件对话框。
#[must_use]
pub fn save_file(config: FileDialogConfig) -> Option<PathBuf> {
    if let Some(mock) = peek_mock_paths() {
        return mock.into_iter().next();
    }
    #[cfg(windows)]
    {
        win32::pick_save(&config)
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        crate::linux_dbus::portal_save_file(&config)
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        let _ = config;
        None
    }
}

/// 在工作线程上运行的非阻塞异步单文件选择对话框。
pub fn open_file_async<F: FnOnce(Option<PathBuf>) + Send + 'static>(
    config: FileDialogConfig,
    on_complete: F,
) {
    std::thread::spawn(move || {
        let result = open_file(config);
        on_complete(result);
    });
}

/// 在工作线程上运行的非阻塞异步多文件选择对话框。
pub fn open_files_async<F: FnOnce(Vec<PathBuf>) + Send + 'static>(
    config: FileDialogConfig,
    on_complete: F,
) {
    std::thread::spawn(move || {
        let result = open_files(config);
        on_complete(result);
    });
}

/// 在工作线程上运行的非阻塞异步保存文件选择对话框。
pub fn save_file_async<F: FnOnce(Option<PathBuf>) + Send + 'static>(
    config: FileDialogConfig,
    on_complete: F,
) {
    std::thread::spawn(move || {
        let result = save_file(config);
        on_complete(result);
    });
}

fn mock_dialog_slot() -> &'static Mutex<Option<Vec<PathBuf>>> {
    static MOCK_PATHS: OnceLock<Mutex<Option<Vec<PathBuf>>>> = OnceLock::new();
    MOCK_PATHS.get_or_init(|| Mutex::new(None))
}

/// 注入或清除供自动化测试 / E2E 验收使用的单路径模拟对话框返回值。
///
/// 当设置了路径或环境变量 `UNBOUND_E2E_DIALOG_PATH` 非空时，`open_file`、`open_files`、
/// `save_file`、`pick_folder` 与 `pick_folders` 将立即返回该路径而不弹出模态系统窗口。
pub fn set_mock_dialog_path(path: Option<PathBuf>) {
    set_mock_dialog_paths(path.map(|p| vec![p]));
}

/// 注入或清除供自动化测试 / E2E 验收使用的多路径模拟对话框返回值。
///
/// 传入 `Some(paths)` 后，多选接口（`open_files`、`pick_folders`）将原样返回完整列表，
/// 单选接口（`open_file`、`save_file`、`pick_folder`）返回首项；传入 `None` 清除模拟桩。
pub fn set_mock_dialog_paths(paths: Option<Vec<PathBuf>>) {
    if let Ok(mut guard) = mock_dialog_slot().lock() {
        *guard = paths;
    }
}

fn peek_mock_paths() -> Option<Vec<PathBuf>> {
    if let Ok(guard) = mock_dialog_slot().lock() {
        if let Some(paths) = guard.clone() {
            return Some(paths);
        }
    }
    if let Ok(env_paths) = std::env::var("UNBOUND_E2E_DIALOG_PATHS") {
        let parsed: Vec<PathBuf> = std::env::split_paths(&env_paths)
            .filter(|p| !p.as_os_str().is_empty())
            .collect();
        if !parsed.is_empty() {
            return Some(parsed);
        }
    }
    if let Ok(env_path) = std::env::var("UNBOUND_E2E_DIALOG_PATH") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            return Some(vec![PathBuf::from(trimmed)]);
        }
    }
    None
}

/// 同步打开单文件夹选择对话框（Windows 使用原生 `IFileOpenDialog` + `FOS_PICKFOLDERS`）。
#[must_use]
pub fn pick_folder(config: FileDialogConfig) -> Option<PathBuf> {
    if let Some(mock) = peek_mock_paths() {
        return mock.into_iter().next();
    }
    #[cfg(windows)]
    {
        let mut cfg = config;
        cfg.multi_select = false;
        win32::pick_open(&cfg, true).into_iter().next()
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        let mut cfg = config;
        cfg.multi_select = false;
        crate::linux_dbus::portal_pick_folder(&cfg)
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        let _ = config;
        None
    }
}

/// 同步打开多文件夹选择对话框（Windows 使用 `FOS_PICKFOLDERS | FOS_ALLOWMULTISELECT`）。
#[must_use]
pub fn pick_folders(config: FileDialogConfig) -> Vec<PathBuf> {
    if let Some(mock) = peek_mock_paths() {
        return mock;
    }
    #[cfg(windows)]
    {
        let mut cfg = config;
        cfg.multi_select = true;
        win32::pick_open(&cfg, true)
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        let mut cfg = config;
        cfg.multi_select = true;
        crate::linux_dbus::portal_pick_folders(&cfg)
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        let _ = config;
        Vec::new()
    }
}

/// 在工作线程上运行的非阻塞异步单文件夹选择对话框。
pub fn pick_folder_async<F: FnOnce(Option<PathBuf>) + Send + 'static>(
    config: FileDialogConfig,
    on_complete: F,
) {
    std::thread::spawn(move || {
        let result = pick_folder(config);
        on_complete(result);
    });
}

/// 在工作线程上运行的非阻塞异步多文件夹选择对话框。
pub fn pick_folders_async<F: FnOnce(Vec<PathBuf>) + Send + 'static>(
    config: FileDialogConfig,
    on_complete: F,
) {
    std::thread::spawn(move || {
        let result = pick_folders(config);
        on_complete(result);
    });
}

/// 将文本编码为以空字符结尾的 UTF-16 缓冲，并过滤内嵌 NUL 防止 Win32 截断。
#[cfg(any(windows, test))]
fn encode_utf16_nul_sanitized(text: &str) -> Vec<u16> {
    let mut wide: Vec<u16> = text
        .chars()
        .filter(|&c| c != '\0')
        .collect::<String>()
        .encode_utf16()
        .collect();
    wide.push(0);
    wide
}

/// 原生崩溃对话框的模态心跳 RAII 守卫。
///
/// 进入时记录进入前的 [`crate::heartbeat::MainLoopPhase`] 并持有
/// [`crate::heartbeat::MainLoopHeartbeat::enter_modal_guard`] 切入 `ModalLoop`，
/// 防止 `MessageBoxW` 等系统原生模态阻塞期间触发外部看门狗假阳性卡死转储；
/// 退出或 panic unwind 时先释放内层模态守卫，并在最外层模态退出时精确还原先前阶段。
struct NativeCrashDialogModalGuard<'a> {
    heartbeat: &'a crate::heartbeat::MainLoopHeartbeat,
    previous_phase: crate::heartbeat::MainLoopPhase,
    modal_guard: Option<crate::heartbeat::MainLoopModalGuard<'a>>,
}

impl<'a> NativeCrashDialogModalGuard<'a> {
    fn enter(heartbeat: &'a crate::heartbeat::MainLoopHeartbeat) -> Self {
        let previous_phase = heartbeat.snapshot().phase;
        let modal_guard = Some(heartbeat.enter_modal_guard());
        Self {
            heartbeat,
            previous_phase,
            modal_guard,
        }
    }
}

impl Drop for NativeCrashDialogModalGuard<'_> {
    fn drop(&mut self) {
        drop(self.modal_guard.take());
        if self.heartbeat.modal_depth() == 0
            && self.previous_phase != crate::heartbeat::MainLoopPhase::ModalLoop
        {
            self.heartbeat.set_phase(self.previous_phase);
        }
    }
}

/// 在持有模态心跳 RAII 守卫的作用域内执行原生崩溃对话框逻辑，退出后精确还原原阶段。
fn with_native_crash_dialog_modal_guard<R>(
    heartbeat: &crate::heartbeat::MainLoopHeartbeat,
    f: impl FnOnce() -> R,
) -> R {
    let _modal_guard = NativeCrashDialogModalGuard::enter(heartbeat);
    f()
}

/// 弹出操作系统原生崩溃对话框，询问用户是否复制完整诊断报告（ADR-0068）。
///
/// 入口通过 RAII 模态心跳守卫将主循环标记为 `ModalLoop`，避免弹窗阻塞期间被看门狗误判卡死。
///
/// * **Windows**：调用 Win32 原生 `MessageBoxW`（不依赖可能已损坏的 Vulkan/UI 管线），
///   用户点击「是」时返回 `true`。
/// * **其他平台**：不强依赖外部对话框二进制，直接返回 `false`。
#[must_use]
pub fn show_native_crash_dialog(title: &str, summary: &str) -> bool {
    with_native_crash_dialog_modal_guard(crate::heartbeat::MainLoopHeartbeat::global(), || {
        #[cfg(windows)]
        {
            use ::windows::Win32::UI::WindowsAndMessaging::{
                IDYES, MB_ICONERROR, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
            };
            use ::windows::core::PCWSTR;
            let title_w = encode_utf16_nul_sanitized(title);
            let body_w = encode_utf16_nul_sanitized(summary);
            // SAFETY: `body_w` 与 `title_w` 均以 NUL 结尾且在调用期间保持存活；`hwnd = None` 为合法顶层对话框调用。
            let choice = unsafe {
                MessageBoxW(
                    None,
                    PCWSTR(body_w.as_ptr()),
                    PCWSTR(title_w.as_ptr()),
                    MB_YESNO | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST,
                )
            };
            choice == IDYES
        }
        #[cfg(not(windows))]
        {
            let _ = (title, summary);
            false
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_dialog_path_intercepts_open_files_as_well_as_open_file() {
        let sample = PathBuf::from("/tmp/mock_selection.png");
        set_mock_dialog_path(Some(sample.clone()));
        assert_eq!(open_file(FileDialogConfig::default()), Some(sample.clone()));
        assert_eq!(
            open_files(FileDialogConfig::default()),
            vec![sample.clone()]
        );
        assert_eq!(
            pick_folder(FileDialogConfig::default()),
            Some(sample.clone())
        );
        assert_eq!(pick_folders(FileDialogConfig::default()), vec![sample]);
        set_mock_dialog_path(None);
    }

    #[test]
    fn mock_dialog_paths_supports_multi_file_and_multi_folder_selection() {
        let samples = vec![
            PathBuf::from("/tmp/dir_a"),
            PathBuf::from("/tmp/dir_b"),
            PathBuf::from("/tmp/dir_c"),
        ];
        set_mock_dialog_paths(Some(samples.clone()));
        assert_eq!(pick_folders(FileDialogConfig::default()), samples);
        assert_eq!(open_files(FileDialogConfig::default()), samples);
        assert_eq!(
            pick_folder(FileDialogConfig::default()),
            Some(PathBuf::from("/tmp/dir_a"))
        );
        assert_eq!(
            open_file(FileDialogConfig::default()),
            Some(PathBuf::from("/tmp/dir_a"))
        );
        set_mock_dialog_paths(None);
    }

    #[test]
    fn normalize_filter_specs_cleans_delimiters_and_adds_fallback() {
        assert_eq!(
            normalize_filter_specs(&[]),
            vec![("All Files (*.*)".to_owned(), "*.*".to_owned())]
        );
        let cleaned = normalize_filter_specs(&[
            ("  Images  ".to_owned(), "*.png, *.jpg  *.webp;".to_owned()),
            ("   ".to_owned(), "*.gif".to_owned()),
            ("EmptyPat".to_owned(), " ; , ".to_owned()),
        ]);
        assert_eq!(
            cleaned,
            vec![("Images".to_owned(), "*.png;*.jpg;*.webp".to_owned())]
        );
    }

    #[test]
    fn infer_default_extension_prefers_default_name_then_first_concrete_filter() {
        let filters = vec![
            ("All (*.*)".to_owned(), "*.*".to_owned()),
            ("PNG (*.png)".to_owned(), "*.png;*.apng".to_owned()),
        ];
        assert_eq!(
            infer_default_extension(Some("export.webp"), &filters),
            Some("webp".to_owned())
        );
        assert_eq!(
            infer_default_extension(Some("no_ext"), &filters),
            Some("png".to_owned())
        );
        assert_eq!(
            infer_default_extension(None, &filters),
            Some("png".to_owned())
        );
        assert_eq!(
            infer_default_extension(None, &[("All".to_owned(), "*.*".to_owned())]),
            None
        );
    }

    #[test]
    fn utf16_sanitized_encoding_strips_embedded_nul_and_terminates() {
        let encoded = encode_utf16_nul_sanitized("a\0b");
        assert_eq!(encoded, vec![u16::from(b'a'), u16::from(b'b'), 0]);
    }

    #[test]
    fn native_crash_dialog_modal_guard_switches_to_modal_loop_and_restores_previous_phase() {
        use crate::heartbeat::{MainLoopHeartbeat, MainLoopPhase};

        let heartbeat = MainLoopHeartbeat::new();

        // 1. Rendering 原阶段进入弹窗期间切为 ModalLoop，退出后精确还原为 Rendering。
        heartbeat.set_phase(MainLoopPhase::Rendering);
        let result = with_native_crash_dialog_modal_guard(&heartbeat, || {
            let snap = heartbeat.snapshot();
            assert_eq!(snap.phase, MainLoopPhase::ModalLoop);
            assert_eq!(heartbeat.modal_depth(), 1);
            assert!(!heartbeat.is_stalled_at(snap.entered_at_ms.saturating_add(60_000), 5_000));
            true
        });
        assert!(result);
        assert_eq!(heartbeat.modal_depth(), 0);
        assert_eq!(heartbeat.snapshot().phase, MainLoopPhase::Rendering);

        // 2. EventDispatch 原阶段进入弹窗期间切为 ModalLoop，退出后精确还原为 EventDispatch。
        heartbeat.set_phase(MainLoopPhase::EventDispatch);
        let result = with_native_crash_dialog_modal_guard(&heartbeat, || {
            assert_eq!(heartbeat.snapshot().phase, MainLoopPhase::ModalLoop);
            assert_eq!(heartbeat.modal_depth(), 1);
            false
        });
        assert!(!result);
        assert_eq!(heartbeat.modal_depth(), 0);
        assert_eq!(heartbeat.snapshot().phase, MainLoopPhase::EventDispatch);

        // 3. 异常 unwind 路径下 RAII 守卫同样必须精确还原先前阶段且不残留 ModalLoop。
        heartbeat.set_phase(MainLoopPhase::Rendering);
        let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            with_native_crash_dialog_modal_guard(&heartbeat, || {
                assert_eq!(heartbeat.snapshot().phase, MainLoopPhase::ModalLoop);
                panic!("simulated crash dialog panic");
            });
        }));
        assert!(unwind.is_err());
        assert_eq!(heartbeat.modal_depth(), 0);
        assert_eq!(heartbeat.snapshot().phase, MainLoopPhase::Rendering);
    }
}
