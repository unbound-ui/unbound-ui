//! 桌面壁纸读取：路径解析、解码缓存与主屏逻辑尺寸。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use crate::rgba_image::{RgbaImage, decode_image};

/// 显式指定自绘云母壁纸路径的环境变量名（Linux 三级回退的第一级）。
pub const WALLPAPER_ENV_VAR: &str = "UNBOUND_WALLPAPER_PATH";

/// Linux / WSLg 未注入主屏几何时的默认主屏物理尺寸（1080p）。
#[cfg(not(target_os = "windows"))]
const DEFAULT_NON_WINDOWS_PRIMARY_SCREEN: (u32, u32) = (1920, 1080);

/// 内置程序化渐变底图的稳定来源指纹。
#[cfg(not(target_os = "windows"))]
const PROCEDURAL_WALLPAPER_STAMP: WallpaperStamp = WallpaperStamp {
    path_hash: 0x554E_424F_554E_4431,
    modified_secs: 1,
    modified_nanos: 0,
    len: 1280 * 720 * 4,
};

/// 外部窗口宿主（如 Wayland `wl_output`）注入的主屏物理尺寸与缩放因子。
#[derive(Copy, Clone, Debug, PartialEq)]
struct PrimaryScreenMetrics {
    width: u32,
    height: u32,
    scale: f32,
}

static PRIMARY_SCREEN_OVERRIDE: OnceLock<Mutex<Option<PrimaryScreenMetrics>>> = OnceLock::new();

/// 注入主屏物理尺寸与缩放因子（供 Wayland `wl_output` 等跨平台窗口宿主回填）。
///
/// 传入无效尺寸或非正缩放时忽略更新；调用 [`clear_primary_screen_metrics`] 可恢复默认行为。
pub fn set_primary_screen_metrics(physical_width: u32, physical_height: u32, scale: f32) {
    if physical_width == 0 || physical_height == 0 || !scale.is_finite() || scale <= 0.0 {
        return;
    }
    let lock = PRIMARY_SCREEN_OVERRIDE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = Some(PrimaryScreenMetrics {
            width: physical_width,
            height: physical_height,
            scale,
        });
    }
}

/// 清除外部注入的主屏几何覆盖，回退至平台默认查询或内置默认尺寸。
pub fn clear_primary_screen_metrics() {
    let lock = PRIMARY_SCREEN_OVERRIDE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = None;
    }
}

fn injected_primary_screen_metrics() -> Option<PrimaryScreenMetrics> {
    let lock = PRIMARY_SCREEN_OVERRIDE.get_or_init(|| Mutex::new(None));
    lock.lock().ok().and_then(|guard| *guard)
}

/// 已解码并降采样后的壁纸。按「文件修改时间 + 大小 + 目标最大边长」失效，
/// 避免反复解码 4K JPEG，同时确保全局缓存仅常驻降采样结果而不滞留全分辨率原图。
struct CachedWallpaper {
    path: PathBuf,
    modified: SystemTime,
    len: u64,
    max_dim: u32,
    image: Arc<RgbaImage>,
}

static CACHE: OnceLock<Mutex<Option<CachedWallpaper>>> = OnceLock::new();
static PROCEDURAL_FALLBACK: OnceLock<Arc<RgbaImage>> = OnceLock::new();

/// 主动清空壁纸解码缓存，立即释放常驻壁纸像素内存。
///
/// 切换为纯色背景或无云母后景时调用，避免降采样壁纸继续滞留 RSS。
pub fn clear_wallpaper_cache() {
    if let Some(cache) = CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            *guard = None;
        }
    }
}

#[cfg(test)]
fn cached_wallpaper_dimensions() -> Option<(u32, u32)> {
    let cache = CACHE.get()?;
    let guard = cache.lock().ok()?;
    guard.as_ref().map(|entry| entry.image.dimensions())
}

/// Linux 壁纸三级回退的解析来源。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WallpaperSourceKind {
    /// 第一级：由 `UNBOUND_WALLPAPER_PATH` 环境变量显式指定的文件。
    EnvVar(PathBuf),
    /// 第二级：从 GNOME / KDE 桌面配置读取到的壁纸文件。
    DesktopConfig(PathBuf),
    /// 第三级：无可用桌面壁纸文件时使用的内置程序化渐变底图。
    ProceduralFallback,
}

/// 按三级优先级解析壁纸来源（纯逻辑接缝，便于无头测试）：
/// 1. 环境变量路径（存在且为文件）；
/// 2. 桌面环境配置路径（存在且为文件）；
/// 3. 内置程序化渐变底图。
#[must_use]
pub fn resolve_wallpaper_source_with<F>(
    env_candidate: Option<PathBuf>,
    desktop_candidate: Option<PathBuf>,
    is_file: F,
) -> WallpaperSourceKind
where
    F: Fn(&Path) -> bool,
{
    if let Some(path) = env_candidate {
        if !path.as_os_str().is_empty() && is_file(&path) {
            return WallpaperSourceKind::EnvVar(path);
        }
    }
    if let Some(path) = desktop_candidate {
        if !path.as_os_str().is_empty() && is_file(&path) {
            return WallpaperSourceKind::DesktopConfig(path);
        }
    }
    WallpaperSourceKind::ProceduralFallback
}

/// 解析 GNOME `gsettings` 返回的 `picture-uri` / `picture-uri-dark` 文本为本地路径。
#[must_use]
pub fn parse_gnome_picture_uri(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim().trim_matches('\'').trim_matches('"').trim();
    if trimmed.is_empty() || trimmed == "none" {
        return None;
    }
    let stripped = trimmed
        .strip_prefix("file://")
        .map(percent_decode_path)
        .unwrap_or_else(|| trimmed.to_owned());
    let is_posix_abs = stripped.starts_with('/');
    let path = PathBuf::from(stripped);
    (path.is_absolute() || is_posix_abs).then_some(path)
}

/// 解析 KDE Plasma `plasma-org.kde.plasma.desktop-appletsrc` 中的 `Image=` 壁纸路径。
#[must_use]
pub fn parse_kde_wallpaper_config(content: &str) -> Option<PathBuf> {
    for line in content.lines() {
        let trimmed = line.trim();
        let Some(value) = trimmed.strip_prefix("Image=") else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        let stripped = value
            .strip_prefix("file://")
            .map(percent_decode_path)
            .unwrap_or_else(|| value.to_owned());
        let is_posix_abs = stripped.starts_with('/');
        let path = PathBuf::from(stripped);
        if path.is_absolute() || is_posix_abs {
            return Some(path);
        }
    }
    None
}

fn percent_decode_path(input: &str) -> String {
    if !input.as_bytes().contains(&b'%') {
        return input.to_owned();
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out)
        .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned())
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// 生成并缓存内置的轻量程序化柔和渐变底图（1280×720）。
///
/// 采用多瓣柔和色彩渐变（冷蓝、青蓝与暖紫光晕），在经过 `sigma = 16.0` 的云母磨砂
/// 与主题明度压缩后，仍保留清晰的明暗层次与色相过渡，确保 WSLg 无壁纸环境开箱可用。
#[must_use]
pub fn procedural_fallback_wallpaper() -> Arc<RgbaImage> {
    Arc::clone(PROCEDURAL_FALLBACK.get_or_init(|| {
        const W: u32 = 1280;
        const H: u32 = 720;
        let mut buf = RgbaImage::new(W, H);
        let inv_w = 1.0 / f32::from(W as u16 - 1);
        let inv_h = 1.0 / f32::from(H as u16 - 1);
        for y in 0..H {
            let v = y as f32 * inv_h;
            for x in 0..W {
                let u = x as f32 * inv_w;
                // 基底斜向冷色调渐变
                let diag = (u * 0.65 + v * 0.35).clamp(0.0, 1.0);
                let mut r = 24.0 + 48.0 * diag;
                let mut g = 46.0 + 72.0 * (1.0 - v * 0.5);
                let mut b = 98.0 + 96.0 * (1.0 - diag * 0.4);

                // 左上青蓝主光晕
                let d1 = (u - 0.28).powi(2) * 1.4 + (v - 0.32).powi(2) * 2.2;
                let lobe1 = (-d1 * 4.5).exp();
                r += 36.0 * lobe1;
                g += 118.0 * lobe1;
                b += 132.0 * lobe1;

                // 右下暖紫/玫红辅光晕，拉出跨屏幕色相与明度带宽
                let d2 = (u - 0.76).powi(2) * 1.6 + (v - 0.68).powi(2) * 2.0;
                let lobe2 = (-d2 * 4.0).exp();
                r += 148.0 * lobe2;
                g += 44.0 * lobe2;
                b += 108.0 * lobe2;

                // 顶部柔和亮带
                let d3 = (u - 0.55).powi(2) * 2.2 + (v - 0.16).powi(2) * 3.5;
                let lobe3 = (-d3 * 5.0).exp();
                r += 64.0 * lobe3;
                g += 86.0 * lobe3;
                b += 92.0 * lobe3;

                buf.put_pixel(
                    x,
                    y,
                    [
                        r.clamp(0.0, 255.0).round() as u8,
                        g.clamp(0.0, 255.0).round() as u8,
                        b.clamp(0.0, 255.0).round() as u8,
                        255,
                    ],
                );
            }
        }
        Arc::new(buf)
    }))
}

#[cfg(not(target_os = "windows"))]
fn linux_desktop_wallpaper_path() -> Option<PathBuf> {
    // 1. GNOME（先深色再默认）
    for key in ["picture-uri-dark", "picture-uri"] {
        if let Ok(output) = std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.background", key])
            .output()
        {
            if output.status.success() {
                if let Ok(stdout) = std::str::from_utf8(&output.stdout) {
                    if let Some(path) = parse_gnome_picture_uri(stdout) {
                        if path.is_file() {
                            return Some(path);
                        }
                    }
                }
            }
        }
    }

    // 2. KDE Plasma
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    if let Some(cfg_dir) = config_home {
        let kde_rc = cfg_dir.join("plasma-org.kde.plasma.desktop-appletsrc");
        const MAX_KDE_RC_BYTES: u64 = 4 * 1024 * 1024;
        if std::fs::metadata(&kde_rc).is_ok_and(|meta| meta.len() <= MAX_KDE_RC_BYTES) {
            if let Ok(content) = std::fs::read_to_string(kde_rc) {
                if let Some(path) = parse_kde_wallpaper_config(&content) {
                    if path.is_file() {
                        return Some(path);
                    }
                }
            }
        }
    }

    None
}

/// 当前桌面壁纸的静态文件路径。
///
/// Windows 读取系统壁纸注册/SPI 路径；Linux 按 `UNBOUND_WALLPAPER_PATH` → GNOME/KDE
/// 桌面配置顺序探测。返回 `None` 时，Linux 在 [`load_wallpaper`] 中自动回退至内置程序化渐变底图。
#[must_use]
pub fn wallpaper_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        windows_wallpaper_path()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let env_candidate = std::env::var_os(WALLPAPER_ENV_VAR).map(PathBuf::from);
        if let Some(ref p) = env_candidate {
            if !p.as_os_str().is_empty() && p.is_file() {
                return Some(p.clone());
            }
        }
        let desktop_candidate = linux_desktop_wallpaper_path();
        match resolve_wallpaper_source_with(env_candidate, desktop_candidate, Path::is_file) {
            WallpaperSourceKind::EnvVar(p) | WallpaperSourceKind::DesktopConfig(p) => Some(p),
            WallpaperSourceKind::ProceduralFallback => None,
        }
    }
}

/// 壁纸查询上下文：可选携带目标窗口句柄与显示器句柄，用于多屏独立壁纸与虚拟桌面壁纸解析。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct WallpaperQuery {
    /// 目标窗口原生句柄（Windows 下为 `HWND` 指针值；用于查询所在虚拟桌面 GUID 与显示器）。
    pub hwnd: Option<isize>,
    /// 目标显示器原生句柄（Windows 下为 `HMONITOR` 指针值；优先于 `hwnd` 自动推导）。
    pub monitor_handle: Option<isize>,
}

impl WallpaperQuery {
    /// 按目标窗口原生句柄构造壁纸查询。
    #[must_use]
    pub const fn for_window(hwnd: isize) -> Self {
        Self {
            hwnd: Some(hwnd),
            monitor_handle: None,
        }
    }

    /// 附加目标显示器原生句柄。
    #[must_use]
    pub const fn with_monitor(mut self, monitor_handle: isize) -> Self {
        self.monitor_handle = Some(monitor_handle);
        self
    }
}

/// 解析出的桌面壁纸内容（静态图片路径或系统纯色背景）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WallpaperContent {
    /// 本地静态壁纸文件路径。
    ImagePath(PathBuf),
    /// 系统纯色桌面背景（sRGB8 RGBA）。
    SolidColor([u8; 4]),
}

/// 系统桌面壁纸契合方式（对应 Windows `IDesktopWallpaper::GetPosition()` 的
/// `DESKTOP_WALLPAPER_POSITION`）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum WallpaperPosition {
    /// 居中（`DWPOS_CENTER = 0`）。
    Center,
    /// 平铺（`DWPOS_TILE = 1`）。
    Tile,
    /// 拉伸（`DWPOS_STRETCH = 2`）。
    Stretch,
    /// 适应（`DWPOS_FIT = 3`）。
    Fit,
    /// 填充（`DWPOS_FILL = 4`，默认契合方式）。
    #[default]
    Fill,
    /// 跨屏（`DWPOS_SPAN = 5`；单屏渲染器可按跨屏虚拟桌面裁切或回退至填充）。
    Span,
}

/// 将 Win32 `DESKTOP_WALLPAPER_POSITION` 原始整数值映射为 [`WallpaperPosition`]。
///
/// 未知取值安全回退至 [`WallpaperPosition::Fill`]。
#[must_use]
pub const fn wallpaper_position_from_dwpos(raw: i32) -> WallpaperPosition {
    match raw {
        0 => WallpaperPosition::Center,
        1 => WallpaperPosition::Tile,
        2 => WallpaperPosition::Stretch,
        3 => WallpaperPosition::Fit,
        4 => WallpaperPosition::Fill,
        5 => WallpaperPosition::Span,
        _ => WallpaperPosition::Fill,
    }
}

/// Windows 单台显示器经 `IDesktopWallpaper` 查询得到的壁纸条目（纯逻辑接缝输入）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopMonitorWallpaper {
    /// 该显示器矩形是否与目标窗口/显示器精确匹配。
    pub rect_matches: bool,
    /// `IDesktopWallpaper::GetWallpaper` 返回的原始路径文本：
    /// `None` 表示 COM 查询失败，`Some("")` 表示该显示器明确处于纯色背景模式。
    pub wallpaper_path: Option<String>,
}

/// Windows 壁纸解析链路的纯逻辑输入快照（与 Win32 COM / 注册表解耦，供跨平台单测覆盖）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowsWallpaperResolutionInput {
    /// 虚拟桌面注册表 `Wallpaper` 键值（空串或缺失均视为未设置独立壁纸）。
    pub virtual_desktop_wallpaper: Option<String>,
    /// `IDesktopWallpaper` 枚举到的各显示器壁纸条目（COM 不可用时为空）。
    pub desktop_monitors: Vec<DesktopMonitorWallpaper>,
    /// `IDesktopWallpaper::GetBackgroundColor()` 解析出的纯色背景（sRGB8 RGBA）。
    pub background_color: Option<[u8; 4]>,
    /// `IDesktopWallpaper::GetPosition()` 映射出的系统壁纸契合方式。
    pub position: WallpaperPosition,
    /// `SPI_GETDESKWALLPAPER` 返回的传统壁纸路径。
    pub spi_wallpaper_path: Option<PathBuf>,
    /// `%APPDATA%\Microsoft\Windows\Themes\TranscodedWallpaper` 残留转码壁纸路径。
    pub transcoded_wallpaper_path: Option<PathBuf>,
}

/// Windows 壁纸解析纯逻辑决策函数：
///
/// 1. 优先采用非空且文件存在的虚拟桌面独立壁纸；为空或缺失时正常回退至 `IDesktopWallpaper`；
/// 2. 在 `IDesktopWallpaper` 条目中，若目标显示器精确匹配（`rect_matches == true`）：
///    - 返回有效文件路径时直接采用该图片；
///    - 返回空串 `""` 时**直接短路返回 `WallpaperContent::SolidColor`**，严禁穿透读取
///      `SPI_GETDESKWALLPAPER` 或残留 `TranscodedWallpaper`；
/// 3. 若未匹配到具体目标显示器，优先取首个有效显示器图片；若所有成功返回的显示器均为
///    空串 `""`，同样短路返回 `WallpaperContent::SolidColor`；
/// 4. 仅在 `IDesktopWallpaper` 不可用或未得出明确结论时，才回退至
///    `SPI_GETDESKWALLPAPER` → `TranscodedWallpaper` → `background_color`。
#[must_use]
pub fn resolve_windows_wallpaper_content<F>(
    input: &WindowsWallpaperResolutionInput,
    is_file: F,
) -> Option<WallpaperContent>
where
    F: Fn(&Path) -> bool,
{
    if let Some(raw) = input.virtual_desktop_wallpaper.as_deref() {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if is_file(&path) {
                return Some(WallpaperContent::ImagePath(path));
            }
        }
    }

    let mut first_valid: Option<PathBuf> = None;
    let mut saw_empty_monitor = false;
    for monitor in &input.desktop_monitors {
        let Some(raw) = monitor.wallpaper_path.as_deref() else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            if monitor.rect_matches {
                if let Some(rgba) = input.background_color {
                    return Some(WallpaperContent::SolidColor(rgba));
                }
            }
            saw_empty_monitor = true;
            continue;
        }
        let path = PathBuf::from(trimmed);
        if is_file(&path) {
            if monitor.rect_matches {
                return Some(WallpaperContent::ImagePath(path));
            }
            if first_valid.is_none() {
                first_valid = Some(path);
            }
        }
    }

    if let Some(path) = first_valid {
        return Some(WallpaperContent::ImagePath(path));
    }
    if saw_empty_monitor {
        if let Some(rgba) = input.background_color {
            return Some(WallpaperContent::SolidColor(rgba));
        }
    }

    if let Some(path) = input
        .spi_wallpaper_path
        .as_ref()
        .filter(|p| !p.as_os_str().is_empty() && is_file(p))
    {
        return Some(WallpaperContent::ImagePath(path.clone()));
    }
    if let Some(path) = input
        .transcoded_wallpaper_path
        .as_ref()
        .filter(|p| !p.as_os_str().is_empty() && is_file(p))
    {
        return Some(WallpaperContent::ImagePath(path.clone()));
    }
    input.background_color.map(WallpaperContent::SolidColor)
}

/// 面向具体窗口/显示器解析出的桌面壁纸与屏幕几何结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedWallpaper {
    /// 壁纸内容（图片路径或纯色背景）。
    pub content: WallpaperContent,
    /// 系统桌面壁纸契合方式（Windows 来自 `IDesktopWallpaper::GetPosition()`，其他平台默认 `Fill`）。
    pub position: WallpaperPosition,
    /// 目标显示器旋转后的真实物理像素矩形（未知时为 `None`）。
    pub monitor_rect: Option<crate::plan::PixelRect>,
    /// 窗口所在虚拟桌面 GUID 字符串（仅 Windows 虚拟桌面模式可用）。
    pub virtual_desktop_id: Option<String>,
}

/// 将 Windows `GUID` 四段字段格式化为注册表键使用的 `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` 大写形式。
#[must_use]
pub fn format_guid_braced(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        data1,
        data2,
        data3,
        data4[0],
        data4[1],
        data4[2],
        data4[3],
        data4[4],
        data4[5],
        data4[6],
        data4[7],
    )
}

/// 将 Win32 `COLORREF`（`0x00BBGGRR`）转换为 sRGB8 RGBA。
#[must_use]
pub const fn colorref_to_rgba8(colorref: u32) -> [u8; 4] {
    let r = (colorref & 0xFF) as u8;
    let g = ((colorref >> 8) & 0xFF) as u8;
    let b = ((colorref >> 16) & 0xFF) as u8;
    [r, g, b, 255]
}

/// 按窗口/显示器上下文解析当前桌面壁纸（支持 Windows 多屏独立壁纸、虚拟桌面独立壁纸与显示器旋转几何）。
#[must_use]
pub fn resolve_wallpaper(query: WallpaperQuery) -> Option<ResolvedWallpaper> {
    #[cfg(target_os = "windows")]
    {
        windows_resolve_wallpaper_sta(query)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = query;
        let path = wallpaper_path()?;
        Some(ResolvedWallpaper {
            content: WallpaperContent::ImagePath(path),
            position: WallpaperPosition::Fill,
            monitor_rect: primary_screen_rect(),
            virtual_desktop_id: None,
        })
    }
}

/// 读取指定窗口/显示器上下文对应的壁纸源指纹。
#[must_use]
pub fn wallpaper_stamp_for_query(query: WallpaperQuery) -> Option<WallpaperStamp> {
    use std::hash::{Hash, Hasher};

    let Some(resolved) = resolve_wallpaper(query) else {
        #[cfg(not(target_os = "windows"))]
        {
            return Some(PROCEDURAL_WALLPAPER_STAMP);
        }
        #[cfg(target_os = "windows")]
        {
            return None;
        }
    };

    match resolved.content {
        WallpaperContent::ImagePath(path) => {
            let metadata = std::fs::metadata(&path).ok()?;
            let modified = metadata.modified().ok()?;
            let since_epoch = modified.duration_since(SystemTime::UNIX_EPOCH).ok()?;
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            path.hash(&mut hasher);
            resolved.position.hash(&mut hasher);
            if let Some(rect) = resolved.monitor_rect {
                rect.width.hash(&mut hasher);
                rect.height.hash(&mut hasher);
            }
            if let Some(vd) = resolved.virtual_desktop_id.as_deref() {
                vd.hash(&mut hasher);
            }
            Some(WallpaperStamp {
                path_hash: hasher.finish(),
                modified_secs: since_epoch.as_secs(),
                modified_nanos: since_epoch.subsec_nanos(),
                len: metadata.len(),
            })
        }
        WallpaperContent::SolidColor(rgba) => {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            0x0053_4F4C_4944_u64.hash(&mut hasher);
            rgba.hash(&mut hasher);
            if let Some(rect) = resolved.monitor_rect {
                rect.width.hash(&mut hasher);
                rect.height.hash(&mut hasher);
            }
            Some(WallpaperStamp {
                path_hash: hasher.finish(),
                modified_secs: 0,
                modified_nanos: u32::from_le_bytes(rgba),
                len: 0,
            })
        }
    }
}

/// 按窗口/显示器上下文读取并解码壁纸图像，并按 `max_dim` 在加载接缝内完成降采样
/// （纯色背景主动清空壁纸缓存并生成紧凑纯色图像）。
///
/// # Errors
/// Windows 下壁纸路径不可用、读盘失败或图像解码失败时返回可读错误文本。
pub fn load_wallpaper_for_query(
    query: WallpaperQuery,
    max_dim: u32,
) -> Result<(Arc<RgbaImage>, SystemTime, u64), String> {
    let max_dim = max_dim.max(1);
    if query == WallpaperQuery::default() {
        return load_wallpaper(max_dim);
    }
    let Some(resolved) = resolve_wallpaper(query) else {
        #[cfg(not(target_os = "windows"))]
        {
            return Ok((
                procedural_fallback_for_max_dim(max_dim),
                SystemTime::UNIX_EPOCH,
                0,
            ));
        }
        #[cfg(target_os = "windows")]
        {
            return Err("wallpaper unavailable for query".to_string());
        }
    };
    match resolved.content {
        WallpaperContent::ImagePath(path) => match load_wallpaper_from_path(&path, max_dim) {
            Ok(result) => Ok(result),
            Err(err) => {
                #[cfg(not(target_os = "windows"))]
                {
                    let _ = err;
                    Ok((
                        procedural_fallback_for_max_dim(max_dim),
                        SystemTime::UNIX_EPOCH,
                        0,
                    ))
                }
                #[cfg(target_os = "windows")]
                {
                    Err(err)
                }
            }
        },
        WallpaperContent::SolidColor(rgba) => {
            clear_wallpaper_cache();
            let side = 64u32.min(max_dim);
            let img = RgbaImage::from_pixel(side, side, rgba);
            Ok((Arc::new(img), SystemTime::UNIX_EPOCH, 0))
        }
    }
}

/// 壁纸源指纹：路径、修改时间与文件大小。
///
/// 只用于判断“是否需要重新生成”，不参与纹理内容。幻灯片或动态壁纸拿不到静态
/// 文件时为 `None`，此时与另一个 `None` 视为同一来源。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct WallpaperStamp {
    /// 路径哈希。
    pub path_hash: u64,
    /// 修改时间（Unix 纪元秒）。
    pub modified_secs: u64,
    /// 修改时间（纳秒部分）。
    pub modified_nanos: u32,
    /// 文件字节数。
    pub len: u64,
}

/// 读取当前壁纸源指纹；Linux 无静态壁纸文件时返回稳定的内置渐变底图指纹。
#[must_use]
pub fn wallpaper_stamp() -> Option<WallpaperStamp> {
    use std::hash::{Hash, Hasher};

    let Some(path) = wallpaper_path() else {
        #[cfg(not(target_os = "windows"))]
        {
            return Some(PROCEDURAL_WALLPAPER_STAMP);
        }
        #[cfg(target_os = "windows")]
        {
            return None;
        }
    };
    let metadata = std::fs::metadata(&path).ok()?;
    let modified = metadata.modified().ok()?;
    let since_epoch = modified.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    Some(WallpaperStamp {
        path_hash: hasher.finish(),
        modified_secs: since_epoch.as_secs(),
        modified_nanos: since_epoch.subsec_nanos(),
        len: metadata.len(),
    })
}

/// 按最长边不超过 `max_dim` 的约束原地降采样图像；消费原图以确保全分辨率缓冲立即释放。
fn downsample_to_max_dim(image: RgbaImage, max_dim: u32) -> RgbaImage {
    let limit = max_dim.max(1);
    let (width, height) = image.dimensions();
    let longest = width.max(height);
    if longest <= limit || width == 0 || height == 0 {
        return image;
    }
    let ratio = f64::from(limit) / f64::from(longest);
    let target_width = ((f64::from(width) * ratio).round() as u32).clamp(1, limit);
    let target_height = ((f64::from(height) * ratio).round() as u32).clamp(1, limit);
    image.resize_triangle(target_width, target_height)
}

#[cfg(not(target_os = "windows"))]
fn procedural_fallback_for_max_dim(max_dim: u32) -> Arc<RgbaImage> {
    let fallback = procedural_fallback_wallpaper();
    let limit = max_dim.max(1);
    let (width, height) = fallback.dimensions();
    let longest = width.max(height);
    if longest <= limit || width == 0 || height == 0 {
        return fallback;
    }
    // 直接基于引用缩放，避免先整图 clone 3.68 MB RGBA8 缓冲再立刻丢弃。
    let ratio = f64::from(limit) / f64::from(longest);
    let target_width = ((f64::from(width) * ratio).round() as u32).clamp(1, limit);
    let target_height = ((f64::from(height) * ratio).round() as u32).clamp(1, limit);
    Arc::new(fallback.resize_triangle(target_width, target_height))
}

/// 读取并解码当前壁纸，在加载接缝内按 `max_dim` 降采样后缓存（命中缓存时零成本返回）。
///
/// 解码与降采样在锁外进行：4K 壁纸在 debug 构建下可达数百毫秒，不能阻塞同时到达的
/// 第二个请求（主题切换与窗口缩放可能并发触发重建）；全分辨率原图在降采样返回后立即释放，
/// 全局缓存仅常驻降采样结果。
/// 在非 Windows 平台，若壁纸文件缺失或解码失败，自动回退至内置程序化柔和渐变底图。
///
/// # Errors
/// Windows 下路径不可用、读盘失败或图像解码失败时返回可读的错误文本。
pub fn load_wallpaper(max_dim: u32) -> Result<(Arc<RgbaImage>, SystemTime, u64), String> {
    let max_dim = max_dim.max(1);
    let Some(path) = wallpaper_path() else {
        #[cfg(not(target_os = "windows"))]
        {
            return Ok((
                procedural_fallback_for_max_dim(max_dim),
                SystemTime::UNIX_EPOCH,
                0,
            ));
        }
        #[cfg(target_os = "windows")]
        {
            return Err("wallpaper path unavailable".to_string());
        }
    };

    #[allow(clippy::needless_match)]
    match load_wallpaper_from_path(&path, max_dim) {
        Ok(result) => Ok(result),
        Err(err) => {
            #[cfg(not(target_os = "windows"))]
            {
                let _ = err;
                Ok((
                    procedural_fallback_for_max_dim(max_dim),
                    SystemTime::UNIX_EPOCH,
                    0,
                ))
            }
            #[cfg(target_os = "windows")]
            {
                Err(err)
            }
        }
    }
}

fn load_wallpaper_from_path(
    path: &Path,
    max_dim: u32,
) -> Result<(Arc<RgbaImage>, SystemTime, u64), String> {
    let max_dim = max_dim.max(1);
    let metadata =
        std::fs::metadata(path).map_err(|error| format!("wallpaper metadata failed: {error}"))?;
    let modified = metadata
        .modified()
        .map_err(|error| format!("wallpaper modified time failed: {error}"))?;
    let len = metadata.len();
    if len > crate::rgba_image::MAX_IMAGE_INPUT_BYTES as u64 {
        return Err(format!(
            "wallpaper file [{}] size {len} exceeds limit {} bytes",
            path.display(),
            crate::rgba_image::MAX_IMAGE_INPUT_BYTES
        ));
    }

    let cache = CACHE.get_or_init(|| Mutex::new(None));
    {
        let guard = cache
            .lock()
            .map_err(|_| "wallpaper cache poisoned".to_string())?;
        if let Some(entry) = guard.as_ref() {
            if entry.path == path
                && entry.modified == modified
                && entry.len == len
                && entry.max_dim == max_dim
            {
                return Ok((Arc::clone(&entry.image), modified, len));
            }
        }
    }

    let downsampled = {
        let bytes = std::fs::read(path)
            .map_err(|error| format!("reading wallpaper [{}] failed: {error}", path.display()))?;
        // `TranscodedWallpaper` 等文件没有扩展名，按内容嗅探格式。
        let decoded = decode_image(&bytes)
            .map_err(|error| format!("decoding wallpaper [{}] failed: {error}", path.display()))?;
        // 先释放原始编码字节，再消费全分辨率像素执行降采样，避免双份峰值滞留。
        drop(bytes);
        downsample_to_max_dim(decoded, max_dim)
    };

    let mut guard = cache
        .lock()
        .map_err(|_| "wallpaper cache poisoned".to_string())?;
    *guard = Some(CachedWallpaper {
        path: path.to_path_buf(),
        modified,
        len,
        max_dim,
        image: Arc::new(downsampled),
    });
    let entry = guard.as_ref().ok_or("wallpaper cache write failed")?;
    Ok((Arc::clone(&entry.image), modified, len))
}

/// 主屏在屏幕坐标系中的物理矩形。
///
/// 主屏原点固定为 `(0, 0)`；返回的是物理像素，与 `WM_MOVE` / `ClientToScreen`
/// 使用的坐标系一致，可直接和窗口客户区矩形求交。
#[must_use]
pub fn primary_screen_rect() -> Option<crate::plan::PixelRect> {
    if let Some(metrics) = injected_primary_screen_metrics() {
        return Some(crate::plan::PixelRect::new(
            0,
            0,
            metrics.width,
            metrics.height,
        ));
    }
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

        // SAFETY: 两个调用都是无参数的全局指标查询，不涉及指针或句柄。
        let width = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(0) as u32;
        let height = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(0) as u32;
        (width > 0 && height > 0).then(|| crate::plan::PixelRect::new(0, 0, width, height))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let (width, height) = DEFAULT_NON_WINDOWS_PRIMARY_SCREEN;
        Some(crate::plan::PixelRect::new(0, 0, width, height))
    }
}

/// 系统 DPI 缩放（`1.0` 对应 96 DPI）。
///
/// 主屏逻辑构图随缩放变化；自绘纹理把该值纳入失效条件。
#[must_use]
pub fn primary_screen_scale() -> f32 {
    if let Some(metrics) = injected_primary_screen_metrics() {
        return metrics.scale;
    }
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::HiDpi::GetDpiForSystem;

        // SAFETY: 无参数的系统指标查询，不涉及指针或句柄。
        let dpi = unsafe { GetDpiForSystem() };
        if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 }
    }
    #[cfg(not(target_os = "windows"))]
    {
        1.0
    }
}

/// 主屏逻辑尺寸（按系统 DPI 归一化，不含每窗口缩放）。
///
/// Mica 的壁纸取样以**主屏**为参照：Win11 的云母同样只跟随主屏壁纸，
/// 多屏时副屏窗口不会为各自壁纸重新取样。
#[must_use]
pub fn primary_screen_logical_size() -> Option<(u32, u32)> {
    if let Some(metrics) = injected_primary_screen_metrics() {
        let scaled_w = f64::from(metrics.width) / f64::from(metrics.scale);
        let scaled_h = f64::from(metrics.height) / f64::from(metrics.scale);
        if !scaled_w.is_finite() || !scaled_h.is_finite() {
            return None;
        }
        let width = scaled_w.round() as u32;
        let height = scaled_h.round() as u32;
        return (width > 0 && height > 0).then_some((width, height));
    }
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::HiDpi::GetDpiForSystem;
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

        // SAFETY: both calls are infallible queries of system-wide metrics and
        // take no pointers or handles.
        let scale = unsafe { GetDpiForSystem() } as f64 / 96.0;
        if scale <= 0.0 {
            return None;
        }
        // SAFETY: `SM_CXSCREEN` / `SM_CYSCREEN` return the primary display size in
        // physical pixels; no pointers are involved.
        let width = (unsafe { GetSystemMetrics(SM_CXSCREEN) } as f64 / scale).round() as u32;
        let height = (unsafe { GetSystemMetrics(SM_CYSCREEN) } as f64 / scale).round() as u32;
        (width > 0 && height > 0).then_some((width, height))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Some(DEFAULT_NON_WINDOWS_PRIMARY_SCREEN)
    }
}

#[cfg(target_os = "windows")]
fn windows_wallpaper_path() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };

    let mut buffer = vec![0u16; 2048];
    // SAFETY: `buffer` is a writable UTF-16 buffer of `buffer.len()` elements;
    // SPI_GETDESKWALLPAPER writes at most that many code units and reports failure
    // through the returned `Result`.
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buffer.len() as u32,
            Some(buffer.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .ok()?;
    }
    let end = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    let path = PathBuf::from(OsString::from_wide(&buffer[..end]));
    path.is_file().then_some(path)
}

#[cfg(target_os = "windows")]
fn windows_transcoded_wallpaper_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    let path = PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Themes")
        .join("TranscodedWallpaper");
    path.is_file().then_some(path)
}

#[cfg(target_os = "windows")]
fn windows_read_registry_sz(subkey: &str, value_name: &str) -> Option<String> {
    use std::ffi::c_void;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::HSTRING;

    let subkey_w = HSTRING::from(subkey);
    let value_w = HSTRING::from(value_name);
    let mut bytes_needed: u32 = 0;
    // SAFETY: 首次调用仅查询字符串所需字节数，不写入缓冲区。
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &subkey_w,
            &value_w,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&raw mut bytes_needed),
        )
    };
    if status.is_err() || bytes_needed < 2 {
        return None;
    }
    let u16_len = (bytes_needed as usize).div_ceil(2);
    let mut buf = vec![0u16; u16_len];
    let mut actual_bytes = (buf.len() * 2) as u32;
    // SAFETY: `buf` 具有 `actual_bytes` 字节可写空间。
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &subkey_w,
            &value_w,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            Some(&raw mut actual_bytes),
        )
    };
    if status.is_err() {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let text = String::from_utf16_lossy(&buf[..end]).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(target_os = "windows")]
fn windows_resolve_wallpaper_sta(query: WallpaperQuery) -> Option<ResolvedWallpaper> {
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    struct ComGuard;
    impl Drop for ComGuard {
        fn drop(&mut self) {
            // SAFETY: 与成功返回 `S_OK`/`S_FALSE` 的 `CoInitializeEx` 严格配对。
            unsafe { CoUninitialize() };
        }
    }

    // SAFETY: 在当前线程初始化 STA COM 套间；若当前线程已为 MTA（`RPC_E_CHANGED_MODE`），
    // 则自动派生临时 STA 线程执行查询，确保绝不破坏调用方套间状态。
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if hr == RPC_E_CHANGED_MODE {
        return std::thread::Builder::new()
            .name("unbound-wallpaper-sta".to_owned())
            .spawn(move || {
                // SAFETY: 全新线程尚未初始化 COM，可安全进入 STA 套间。
                let inner_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                let _guard = inner_hr.is_ok().then_some(ComGuard);
                windows_resolve_wallpaper_in_sta(query)
            })
            .ok()
            .and_then(|handle| handle.join().ok())
            .flatten();
    }
    let _guard = hr.is_ok().then_some(ComGuard);
    windows_resolve_wallpaper_in_sta(query)
}

#[cfg(target_os = "windows")]
fn windows_resolve_wallpaper_in_sta(query: WallpaperQuery) -> Option<ResolvedWallpaper> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::{
        DesktopWallpaper, IDesktopWallpaper, IVirtualDesktopManager, VirtualDesktopManager,
    };
    use windows::core::{PCWSTR, PWSTR};

    // 1. 解析目标显示器物理矩形（Windows 旋转 90°/270° 后 `rcMonitor` 自动反映真实物理宽高）。
    let target_hwnd = query
        .hwnd
        .filter(|&h| h != 0)
        .map(|h| HWND(h as *mut c_void));
    let target_hmon = query
        .monitor_handle
        .filter(|&m| m != 0)
        .map(|m| HMONITOR(m as *mut c_void))
        .or_else(|| {
            target_hwnd.map(|hwnd| {
                // SAFETY: `hwnd` 非空，仅执行只读显示器句柄查询。
                unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }
            })
        });

    let mut target_rc: Option<RECT> = None;
    let monitor_rect = target_hmon
        .and_then(|hmon| {
            if hmon.0.is_null() {
                return None;
            }
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = core::mem::size_of::<MONITORINFOEXW>() as u32;
            // SAFETY: `cbSize` 已按 `MONITORINFOEXW` 正确初始化。
            let ok = unsafe { GetMonitorInfoW(hmon, &raw mut info.monitorInfo) };
            if !ok.as_bool() {
                return None;
            }
            let rc = info.monitorInfo.rcMonitor;
            target_rc = Some(rc);
            let w = (rc.right - rc.left).max(0) as u32;
            let h = (rc.bottom - rc.top).max(0) as u32;
            (w > 0 && h > 0).then(|| crate::plan::PixelRect::new(rc.left, rc.top, w, h))
        })
        .or_else(primary_screen_rect);

    // 2. 尝试读取虚拟桌面独立壁纸（`IVirtualDesktopManager::GetWindowDesktopId`）。
    let mut virtual_desktop_id: Option<String> = None;
    let mut virtual_desktop_wallpaper: Option<String> = None;
    if let Some(hwnd) = target_hwnd {
        // SAFETY: 当前线程已处于 STA COM 套间。
        if let Ok(vdm) = unsafe {
            CoCreateInstance::<_, IVirtualDesktopManager>(&VirtualDesktopManager, None, CLSCTX_ALL)
        } {
            // SAFETY: `vdm` 为有效 COM 接口指针，`hwnd` 非空。
            if let Ok(guid) = unsafe { vdm.GetWindowDesktopId(hwnd) } {
                let guid_str = format_guid_braced(guid.data1, guid.data2, guid.data3, guid.data4);
                let subkey = format!(
                    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VirtualDesktops\\Desktops\\{guid_str}"
                );
                virtual_desktop_id = Some(guid_str);
                virtual_desktop_wallpaper = windows_read_registry_sz(&subkey, "Wallpaper");
            }
        }
    }

    // 3. 通过 `IDesktopWallpaper` 采集壁纸契合方式、系统纯色背景及多显示器独立壁纸条目。
    let mut position = WallpaperPosition::Fill;
    let mut background_color: Option<[u8; 4]> = None;
    let mut desktop_monitors = Vec::new();
    // SAFETY: 当前线程已处于 STA COM 套间。
    if let Ok(dw) =
        unsafe { CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL) }
    {
        // SAFETY: 查询系统全局壁纸契合方式（居中/平铺/拉伸/适应/填充/跨屏）。
        if let Ok(raw_pos) = unsafe { dw.GetPosition() } {
            position = wallpaper_position_from_dwpos(raw_pos.0);
        }
        // SAFETY: 读取系统桌面纯色背景，供纯色模式短路与最终兜底使用。
        if let Ok(colorref) = unsafe { dw.GetBackgroundColor() } {
            background_color = Some(colorref_to_rgba8(colorref.0));
        }
        // SAFETY: 读取多显示器总数并逐一查询对应壁纸路径。
        if let Ok(count) = unsafe { dw.GetMonitorDevicePathCount() } {
            desktop_monitors.reserve(count as usize);
            for idx in 0..count {
                // SAFETY: `idx < count`，返回的 `PWSTR` 由 `CoTaskMemFree` 释放。
                let Ok(monitor_id) = (unsafe { dw.GetMonitorDevicePathAt(idx) }) else {
                    continue;
                };
                let rect_matches = target_rc.is_some_and(|expected| {
                    // SAFETY: `monitor_id` 为有效 COM 分配宽字符串。
                    unsafe { dw.GetMonitorRECT(PCWSTR(monitor_id.0)) }.is_ok_and(|rc| {
                        rc.left == expected.left
                            && rc.top == expected.top
                            && rc.right == expected.right
                            && rc.bottom == expected.bottom
                    })
                });

                // SAFETY: 查询该显示器对应壁纸路径（纯色模式下返回空串 `""`）。
                let wp_pwstr: Option<PWSTR> = unsafe { dw.GetWallpaper(PCWSTR(monitor_id.0)) }.ok();
                // SAFETY: 释放 `GetMonitorDevicePathAt` 返回的 COM 内存。
                unsafe { CoTaskMemFree(Some(monitor_id.0.cast())) };

                let wallpaper_path = if let Some(wp) = wp_pwstr {
                    // SAFETY: `wp` 为 COM 返回的 NUL 结尾 UTF-16 字符串。
                    let text = unsafe { wp.to_string() }.ok();
                    // SAFETY: 释放 `GetWallpaper` 返回的 COM 内存。
                    unsafe { CoTaskMemFree(Some(wp.0.cast())) };
                    text
                } else {
                    None
                };
                desktop_monitors.push(DesktopMonitorWallpaper {
                    rect_matches,
                    wallpaper_path,
                });
            }
        }
    }

    // 4. 先走纯逻辑主链路（虚拟桌面 → IDesktopWallpaper 多屏与纯色短路），
    //    仅在未命中明确结论时再查询传统 SPI / TranscodedWallpaper 兜底。
    let mut input = WindowsWallpaperResolutionInput {
        virtual_desktop_wallpaper,
        desktop_monitors,
        background_color,
        position,
        spi_wallpaper_path: None,
        transcoded_wallpaper_path: None,
    };
    let content = resolve_windows_wallpaper_content(&input, Path::is_file).or_else(|| {
        input.spi_wallpaper_path = windows_wallpaper_path();
        input.transcoded_wallpaper_path = windows_transcoded_wallpaper_path();
        resolve_windows_wallpaper_content(&input, Path::is_file)
    })?;

    Some(ResolvedWallpaper {
        content,
        position: input.position,
        monitor_rect,
        virtual_desktop_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mica::{DEFAULT_MAX_WIDTH, DEFAULT_SIGMA};
    use crate::selection::MaterialKind;
    use crate::stats::{StatisticsRequest, texture_statistics};

    #[test]
    fn a_wallpaper_path_is_absolute_when_available() {
        if let Some(path) = wallpaper_path() {
            assert!(path.is_absolute(), "wallpaper path must be absolute");
        }
    }

    #[test]
    fn the_primary_screen_has_a_positive_size_on_windows() {
        #[cfg(target_os = "windows")]
        {
            let (width, height) = primary_screen_logical_size().expect("primary screen size");
            assert!(width > 0 && height > 0);
        }
    }

    #[test]
    fn three_tier_wallpaper_resolution_respects_priority() {
        let env_p = PathBuf::from("/tmp/env-wall.png");
        let desk_p = PathBuf::from("/tmp/desk-wall.jpg");

        // 1. 环境变量存在且有效时优先命中
        assert_eq!(
            resolve_wallpaper_source_with(Some(env_p.clone()), Some(desk_p.clone()), |_| true),
            WallpaperSourceKind::EnvVar(env_p.clone())
        );

        // 2. 环境变量文件不存在时回退至桌面配置
        assert_eq!(
            resolve_wallpaper_source_with(Some(env_p.clone()), Some(desk_p.clone()), |p| p
                == desk_p),
            WallpaperSourceKind::DesktopConfig(desk_p.clone())
        );

        // 3. 均不可用时回退至内置程序化渐变底图
        assert_eq!(
            resolve_wallpaper_source_with(Some(env_p), Some(desk_p), |_| false),
            WallpaperSourceKind::ProceduralFallback
        );
    }

    #[test]
    fn desktop_config_parsers_handle_gnome_and_kde_formats() {
        assert_eq!(
            parse_gnome_picture_uri("'file:///home/user/My%20Pictures/wall.png'\n"),
            Some(PathBuf::from("/home/user/My Pictures/wall.png"))
        );
        assert_eq!(parse_gnome_picture_uri("'none'"), None);

        let kde_rc = "[Containments][1][Wallpaper][org.kde.image][General]\nImage=file:///usr/share/wallpapers/Next/contents/images/1920x1080.png\n";
        assert_eq!(
            parse_kde_wallpaper_config(kde_rc),
            Some(PathBuf::from(
                "/usr/share/wallpapers/Next/contents/images/1920x1080.png"
            ))
        );
    }

    #[test]
    fn procedural_fallback_passes_texture_statistics_for_mica_and_mica_alt() {
        let wallpaper = procedural_fallback_wallpaper();
        for material in [MaterialKind::Mica, MaterialKind::MicaAlt] {
            for dark in [false, true] {
                let stats = texture_statistics(&StatisticsRequest {
                    wallpaper: &wallpaper,
                    screen: (1920, 1080),
                    max_width: DEFAULT_MAX_WIDTH,
                    sigma: DEFAULT_SIGMA,
                    dark,
                    material,
                })
                .expect("procedural fallback must produce valid texture statistics");
                assert!(
                    stats.spatial_gradient_energy > 1.0,
                    "expected non-flat gradient energy for {material:?} dark={dark}, got {}",
                    stats.spatial_gradient_energy
                );
                assert!(
                    stats.luminance_bandwidth > 1.0,
                    "expected visible luminance bandwidth for {material:?} dark={dark}, got {}",
                    stats.luminance_bandwidth
                );
                assert!(
                    stats.hue_fidelity > 0.5,
                    "expected preserved hue fidelity for {material:?} dark={dark}, got {}",
                    stats.hue_fidelity
                );
            }
        }
    }

    #[test]
    fn injected_primary_screen_metrics_override_and_clear_cleanly() {
        set_primary_screen_metrics(2560, 1440, 1.25);
        assert_eq!(
            primary_screen_rect(),
            Some(crate::plan::PixelRect::new(0, 0, 2560, 1440))
        );
        assert!((primary_screen_scale() - 1.25).abs() < 1e-4);
        assert_eq!(primary_screen_logical_size(), Some((2048, 1152)));
        clear_primary_screen_metrics();
    }

    #[test]
    fn guid_and_colorref_helpers_format_windows_values_accurately() {
        let guid = format_guid_braced(
            0x1234_5678,
            0x9ABC,
            0xDEF0,
            [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88],
        );
        assert_eq!(guid, "{12345678-9ABC-DEF0-1122-334455667788}");
        // COLORREF 格式为 0x00BBGGRR
        assert_eq!(colorref_to_rgba8(0x00_AA_55_11), [0x11, 0x55, 0xAA, 255]);
        let query = WallpaperQuery::for_window(42).with_monitor(99);
        assert_eq!(query.hwnd, Some(42));
        assert_eq!(query.monitor_handle, Some(99));
    }

    #[test]
    fn wallpaper_position_maps_all_dwpos_values_and_defaults_unknown_to_fill() {
        assert_eq!(wallpaper_position_from_dwpos(0), WallpaperPosition::Center);
        assert_eq!(wallpaper_position_from_dwpos(1), WallpaperPosition::Tile);
        assert_eq!(wallpaper_position_from_dwpos(2), WallpaperPosition::Stretch);
        assert_eq!(wallpaper_position_from_dwpos(3), WallpaperPosition::Fit);
        assert_eq!(wallpaper_position_from_dwpos(4), WallpaperPosition::Fill);
        assert_eq!(wallpaper_position_from_dwpos(5), WallpaperPosition::Span);
        assert_eq!(wallpaper_position_from_dwpos(-1), WallpaperPosition::Fill);
        assert_eq!(wallpaper_position_from_dwpos(99), WallpaperPosition::Fill);
        assert_eq!(WallpaperPosition::default(), WallpaperPosition::Fill);
    }

    #[test]
    fn windows_wallpaper_short_circuits_solid_color_without_reading_transcoded_residue() {
        let solid = [0x10, 0x20, 0x30, 0xFF];
        let input = WindowsWallpaperResolutionInput {
            virtual_desktop_wallpaper: None,
            desktop_monitors: vec![
                DesktopMonitorWallpaper {
                    rect_matches: false,
                    wallpaper_path: Some("C:\\Users\\demo\\other.jpg".to_owned()),
                },
                DesktopMonitorWallpaper {
                    rect_matches: true,
                    wallpaper_path: Some(String::new()),
                },
            ],
            background_color: Some(solid),
            position: WallpaperPosition::Center,
            spi_wallpaper_path: Some(PathBuf::from("C:\\Users\\demo\\stale_spi.jpg")),
            transcoded_wallpaper_path: Some(PathBuf::from(
                "C:\\Users\\demo\\AppData\\Roaming\\Microsoft\\Windows\\Themes\\TranscodedWallpaper",
            )),
        };

        assert_eq!(
            resolve_windows_wallpaper_content(&input, |_| true),
            Some(WallpaperContent::SolidColor(solid))
        );
    }

    #[test]
    fn windows_wallpaper_empty_virtual_desktop_falls_back_to_desktop_wallpaper() {
        let mon_path = PathBuf::from("C:\\Users\\demo\\monitor_b.png");
        let input_with_image = WindowsWallpaperResolutionInput {
            virtual_desktop_wallpaper: Some("   ".to_owned()),
            desktop_monitors: vec![DesktopMonitorWallpaper {
                rect_matches: true,
                wallpaper_path: Some(mon_path.to_string_lossy().into_owned()),
            }],
            background_color: Some([0x22, 0x33, 0x44, 0xFF]),
            position: WallpaperPosition::Fit,
            spi_wallpaper_path: None,
            transcoded_wallpaper_path: None,
        };
        assert_eq!(
            resolve_windows_wallpaper_content(&input_with_image, |p| p == mon_path),
            Some(WallpaperContent::ImagePath(mon_path))
        );

        let solid = [0x05, 0x60, 0xA8, 0xFF];
        let input_with_solid = WindowsWallpaperResolutionInput {
            virtual_desktop_wallpaper: Some(String::new()),
            desktop_monitors: vec![DesktopMonitorWallpaper {
                rect_matches: true,
                wallpaper_path: Some(String::new()),
            }],
            background_color: Some(solid),
            position: WallpaperPosition::Span,
            spi_wallpaper_path: None,
            transcoded_wallpaper_path: Some(PathBuf::from("C:\\stale\\TranscodedWallpaper")),
        };
        assert_eq!(
            resolve_windows_wallpaper_content(&input_with_solid, |_| true),
            Some(WallpaperContent::SolidColor(solid))
        );
    }

    #[test]
    fn windows_wallpaper_prefers_valid_virtual_desktop_and_handles_com_fallback() {
        let vd_path = PathBuf::from("C:\\Users\\demo\\desktop2.jpg");
        let input_vd = WindowsWallpaperResolutionInput {
            virtual_desktop_wallpaper: Some(vd_path.to_string_lossy().into_owned()),
            desktop_monitors: vec![DesktopMonitorWallpaper {
                rect_matches: true,
                wallpaper_path: Some(String::new()),
            }],
            background_color: Some([0x11, 0x22, 0x33, 0xFF]),
            position: WallpaperPosition::Stretch,
            spi_wallpaper_path: None,
            transcoded_wallpaper_path: None,
        };
        assert_eq!(
            resolve_windows_wallpaper_content(&input_vd, |p| p == vd_path),
            Some(WallpaperContent::ImagePath(vd_path))
        );

        // 未指定目标显示器且所有返回路径均为空串时同样短路为纯色，不穿透残留转码壁纸
        let solid = [0x44, 0x55, 0x66, 0xFF];
        let input_all_empty = WindowsWallpaperResolutionInput {
            virtual_desktop_wallpaper: None,
            desktop_monitors: vec![DesktopMonitorWallpaper {
                rect_matches: false,
                wallpaper_path: Some(String::new()),
            }],
            background_color: Some(solid),
            position: WallpaperPosition::Tile,
            spi_wallpaper_path: None,
            transcoded_wallpaper_path: Some(PathBuf::from("C:\\stale\\TranscodedWallpaper")),
        };
        assert_eq!(
            resolve_windows_wallpaper_content(&input_all_empty, |_| true),
            Some(WallpaperContent::SolidColor(solid))
        );

        // IDesktopWallpaper COM 不可用时回退至 TranscodedWallpaper
        let transcoded = PathBuf::from("C:\\Users\\demo\\TranscodedWallpaper");
        let input_com_failed = WindowsWallpaperResolutionInput {
            virtual_desktop_wallpaper: None,
            desktop_monitors: Vec::new(),
            background_color: None,
            position: WallpaperPosition::Fill,
            spi_wallpaper_path: None,
            transcoded_wallpaper_path: Some(transcoded.clone()),
        };
        assert_eq!(
            resolve_windows_wallpaper_content(&input_com_failed, |p| p == transcoded),
            Some(WallpaperContent::ImagePath(transcoded))
        );
    }

    #[test]
    fn downsample_to_max_dim_shrinks_2k_and_4k_inputs_within_limit() {
        // 2560×1440 横屏 2K 壁纸降采样至 max_dim = 640
        let img_2k = RgbaImage::from_pixel(2560, 1440, [48, 96, 160, 255]);
        let small_2k = downsample_to_max_dim(img_2k, DEFAULT_MAX_WIDTH);
        assert_eq!(small_2k.dimensions(), (640, 360));
        assert!(small_2k.width() <= DEFAULT_MAX_WIDTH && small_2k.height() <= DEFAULT_MAX_WIDTH);

        // 3840×2160 横屏 4K 壁纸降采样至 max_dim = 640
        let img_4k = RgbaImage::from_pixel(3840, 2160, [120, 60, 180, 255]);
        let small_4k = downsample_to_max_dim(img_4k, DEFAULT_MAX_WIDTH);
        assert_eq!(small_4k.dimensions(), (640, 360));
        assert!(small_4k.width() <= DEFAULT_MAX_WIDTH && small_4k.height() <= DEFAULT_MAX_WIDTH);

        // 1440×2560 竖屏壁纸按最长边等比约束
        let img_portrait = RgbaImage::from_pixel(1440, 2560, [32, 128, 96, 255]);
        let small_portrait = downsample_to_max_dim(img_portrait, DEFAULT_MAX_WIDTH);
        assert_eq!(small_portrait.dimensions(), (360, 640));
        assert!(
            small_portrait.width() <= DEFAULT_MAX_WIDTH
                && small_portrait.height() <= DEFAULT_MAX_WIDTH
        );

        // 小于 max_dim 的图像保持原尺寸，不放大
        let small_input = RgbaImage::from_pixel(320, 180, [10, 20, 30, 255]);
        let kept = downsample_to_max_dim(small_input, DEFAULT_MAX_WIDTH);
        assert_eq!(kept.dimensions(), (320, 180));

        // max_dim = 0 安全钳位至 1，避免产生零尺寸纹理
        let clamped_input = RgbaImage::from_pixel(16, 16, [255, 255, 255, 255]);
        let clamped = downsample_to_max_dim(clamped_input, 0);
        assert_eq!(clamped.dimensions(), (1, 1));
    }

    #[test]
    fn load_wallpaper_from_path_caches_downsampled_result_and_clears_cache() -> Result<(), String> {
        let large = RgbaImage::from_pixel(2560, 1440, [64, 128, 192, 255]);
        let png_bytes = large
            .encode_png()
            .ok_or_else(|| "failed to encode synthetic 2K wallpaper png".to_string())?;
        drop(large);

        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|error| format!("system clock before unix epoch: {error}"))?
            .as_nanos();
        let temp_path = std::env::temp_dir().join(format!(
            "unbound-backdrop-2702-{}-{nanos}.png",
            std::process::id()
        ));
        std::fs::write(&temp_path, &png_bytes)
            .map_err(|error| format!("failed to write temp wallpaper: {error}"))?;
        drop(png_bytes);

        let result = (|| -> Result<(), String> {
            clear_wallpaper_cache();
            assert_eq!(cached_wallpaper_dimensions(), None);

            // 首次按 max_dim = 640 加载：返回图与全局缓存均须严格 ≤ 640
            let (first, ..) = load_wallpaper_from_path(&temp_path, DEFAULT_MAX_WIDTH)?;
            assert_eq!(first.dimensions(), (640, 360));
            assert!(first.width() <= DEFAULT_MAX_WIDTH && first.height() <= DEFAULT_MAX_WIDTH);
            assert_eq!(cached_wallpaper_dimensions(), Some((640, 360)));

            // 相同 max_dim 再次加载：命中同一 Arc 缓存实例
            let (second, ..) = load_wallpaper_from_path(&temp_path, DEFAULT_MAX_WIDTH)?;
            assert!(Arc::ptr_eq(&first, &second));

            // 变更 max_dim：缓存按新尺寸刷新，不滞留旧条目
            let (smaller, ..) = load_wallpaper_from_path(&temp_path, 320)?;
            assert_eq!(smaller.dimensions(), (320, 180));
            assert_eq!(cached_wallpaper_dimensions(), Some((320, 180)));

            // 主动释放缓存：全局缓存归零
            clear_wallpaper_cache();
            assert_eq!(cached_wallpaper_dimensions(), None);
            Ok(())
        })();

        let _ = std::fs::remove_file(&temp_path);
        result
    }
}
