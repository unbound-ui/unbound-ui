//! Windows 全权限双向文件拖拽闭环、本进程内直通路由、Text/Url 编解码与管理员 30ms 双门禁轮询。
//!
//! 本模块与 [`crate::ole_drag`]、[`crate::z_order`] 协同落地 ADR-0051 架构裁决：
//! 1. **本进程内直通路由（`In-Process Fast Path`）**：无论当前进程是否为管理员权限，
//!    同窗同 Tab、同窗跨 Tab 与跨窗口拖拽均走本进程内直通通道，保持 100% 实时路径、
//!    悬停切页与 `HoldGate` 零降级；
//! 2. **跨程序外拖 30ms 外部反馈探测**：周期采样外部目标进程名、`GetCursorInfo(IDC_NO)`
//!    与目标完整性级别，精准识别非管理员向管理员外拖的 UIPI 硬禁止态并输出结构化反馈；
//! 3. **跨程序拖入权限分流**：非管理员注册原生 OLE `IDropTarget`；管理员自动放行
//!    `ChangeWindowMessageFilterEx(WM_DROPFILES / WM_COPYDATA / 0x0049)` 并调用
//!    `RevokeDragDrop()` 触发降级，同时由受 `mouse_down_inside == false && ActiveDragKind == None`
//!    双门禁保护的 30ms 非侵入式悬停轮询补齐实时视觉提示；
//! 4. **多形态标准载荷编解码**：一期支持 `Files` (`CF_HDROP`)、`Text` (`CF_UNICODETEXT`)、
//!    `Url` (`UniformResourceLocatorW` / `CF_UNICODETEXT` 回退)，并预留 `Image` 与 `VirtualFiles`
//!    平台扩展位。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::ole_drag::{
    DROPEFFECT_COPY_MASK, DROPEFFECT_LINK_MASK, DROPEFFECT_MOVE_MASK, DROPEFFECT_NONE_MASK,
};
use crate::overlay_host::FileDragEffect;
use crate::window::{Modifiers, PlatformError};
use crate::z_order::{TopLevelWindowEntry, ZOrderHitTarget, ZOrderProbeFilter};

/// Win32 标准剪贴板格式 `CF_UNICODETEXT`（值为 13）。
pub const CF_UNICODETEXT_FORMAT: u16 = 13;
/// Win32 标准剪贴板格式 `CF_HDROP`（值为 15）。
pub const CF_HDROP_FORMAT: u16 = 15;
/// Win32 标准剪贴板格式 `CF_DIB`（值为 8）。
pub const CF_DIB_FORMAT: u16 = 8;
/// Win32 标准剪贴板格式 `CF_DIBV5`（值为 17，图像扩展位）。
pub const CF_DIBV5_FORMAT: u16 = 17;
/// Win32 OLE `grfKeyState` 中的鼠标右键标志位（`MK_RBUTTON = 0x0002`）。
pub const MK_RBUTTON_BIT: u32 = 0x0002;
/// Windows 拖拽降级链路所需的未公开消息编号 `WM_COPYGLOBALDATA`（`0x0049`）。
pub const WM_COPYGLOBALDATA: u32 = 0x0049;

/// Windows 注册剪贴板格式名：宽字符 URL（`UniformResourceLocatorW`）。
pub const UNIFORM_RESOURCE_LOCATOR_W_FORMAT_NAME: &str = "UniformResourceLocatorW";
/// 虚拟文件描述符剪贴板格式名（`FileGroupDescriptorW`）。
pub const CFSTR_FILEDESCRIPTORW_FORMAT_NAME: &str = "FileGroupDescriptorW";
/// 虚拟文件内容流剪贴板格式名（`FileContents`）。
pub const CFSTR_FILECONTENTS_FORMAT_NAME: &str = "FileContents";
/// PNG 位图剪贴板格式名（`PNG`）。
pub const PNG_CLIPBOARD_FORMAT_NAME: &str = "PNG";
/// Windows Shell 首选拖放效果格式名（`Preferred DropEffect`）。
pub const CFSTR_PREFERREDDROPEFFECT_FORMAT_NAME: &str = "Preferred DropEffect";
/// Windows Shell 实际已执行拖放效果格式名（`Performed DropEffect`）。
pub const CFSTR_PERFORMEDDROPEFFECT_FORMAT_NAME: &str = "Performed DropEffect";
/// Windows Shell 逻辑已执行拖放效果格式名（`Logical Performed DropEffect`）。
pub const CFSTR_LOGICALPERFORMEDDROPEFFECT_FORMAT_NAME: &str = "Logical Performed DropEffect";

/// 跨程序外拖期间的外部目标与禁止态探测间隔（30ms）。
pub const EXTERNAL_DRAG_PROBE_INTERVAL: Duration = Duration::from_millis(30);
/// 管理员模式下非侵入式外部拖入悬停轮询间隔（30ms）。
pub const ELEVATED_HOVER_POLL_INTERVAL: Duration = Duration::from_millis(30);

/// 当前进程权限提权状态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProcessElevationLevel {
    /// 非 Windows 或无法查询令牌状态时的保守回退。
    #[default]
    Unknown,
    /// 标准用户权限（非管理员）。
    Standard,
    /// 管理员提权进程（UAC Elevated）。
    Elevated,
}

/// Windows 强制完整性级别（Mandatory Integrity Level），用于判定 UIPI 跨权限拦截。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProcessIntegrityLevel {
    /// 无法获取或非 Windows 平台。
    #[default]
    Unknown,
    /// 低完整性级别（`SECURITY_MANDATORY_LOW_RID = 0x1000`）。
    Low,
    /// 中完整性级别（标准桌面进程，`SECURITY_MANDATORY_MEDIUM_RID = 0x2000`）。
    Medium,
    /// 高完整性级别（管理员提权进程，`SECURITY_MANDATORY_HIGH_RID = 0x3000`）。
    High,
    /// 系统完整性级别（`SECURITY_MANDATORY_SYSTEM_RID = 0x4000`）。
    System,
}

impl ProcessIntegrityLevel {
    /// 根据 Windows Integrity SID 的 RID 数值映射为 [`ProcessIntegrityLevel`]。
    #[must_use]
    pub const fn from_win32_rid(rid: u32) -> Self {
        if rid >= 0x4000 {
            Self::System
        } else if rid >= 0x3000 {
            Self::High
        } else if rid >= 0x2000 {
            Self::Medium
        } else if rid >= 0x1000 {
            Self::Low
        } else {
            Self::Unknown
        }
    }

    /// 判断从当前源完整性级别向 `target` 投递 OLE/窗口消息是否会触发 UIPI 硬拦截。
    #[must_use]
    pub const fn is_uipi_blocked_targeting(self, target: Self) -> bool {
        matches!(
            (self, target),
            (Self::Low, Self::Medium | Self::High | Self::System)
                | (Self::Medium, Self::High | Self::System)
                | (Self::High, Self::System)
        )
    }
}

/// 二期扩展位：平台层图像载荷（预留对接 `CF_DIBV5` / `PNG`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformImagePayload {
    /// 图像像素宽度。
    pub width: u32,
    /// 图像像素高度。
    pub height: u32,
    /// 负载格式 MIME（如 `image/png`、`image/bmp`）。
    pub mime: String,
    /// 编码后的原始字节流。
    pub bytes: Vec<u8>,
}

/// 平台层虚拟文件流描述（对接 `CFSTR_FILEDESCRIPTORW` / `CFSTR_FILECONTENTS`）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlatformVirtualFileDescriptor {
    /// 经 CVE-2019-0887 安全净化后的虚拟文件相对路径/文件名。
    pub file_name: String,
    /// 可选字节长度。
    pub file_size: Option<u64>,
    /// 是否为目录条目（含空目录）。
    pub is_directory: bool,
    /// 可选 MIME 类型。
    pub mime: Option<String>,
}

impl From<&crate::virtual_file::VirtualFileDescriptor> for PlatformVirtualFileDescriptor {
    fn from(desc: &crate::virtual_file::VirtualFileDescriptor) -> Self {
        Self {
            file_name: desc.relative_path.to_string_lossy().into_owned(),
            file_size: desc.file_size,
            is_directory: desc.is_directory,
            mime: None,
        }
    }
}

/// 平台层统一多形态拖拽载荷。
///
/// 一期完整打通 `files` (`CF_HDROP`)、`text` (`CF_UNICODETEXT`) 与 `url`
/// (`UniformResourceLocatorW` / `CF_UNICODETEXT` 回退)，同时预留 `image` 与 `virtual_files` 扩展位。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlatformDragPayload {
    /// 本地文件路径列表（对应 `CF_HDROP`）。
    pub files: Vec<PathBuf>,
    /// 纯文本内容（对应 `CF_UNICODETEXT`）。
    pub text: Option<String>,
    /// URL 地址（对应 `UniformResourceLocatorW` 或文本回退）。
    pub url: Option<String>,
    /// 二期扩展位：位图图像载荷。
    pub image: Option<PlatformImagePayload>,
    /// 二期扩展位：虚拟文件流描述符列表。
    pub virtual_files: Vec<PlatformVirtualFileDescriptor>,
}

impl PlatformDragPayload {
    /// 载荷是否完全为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
            && self.text.as_ref().is_none_or(String::is_empty)
            && self.url.as_ref().is_none_or(String::is_empty)
            && self.image.is_none()
            && self.virtual_files.is_empty()
    }

    /// 构造仅包含文件路径列表的载荷。
    #[must_use]
    pub fn from_files(files: Vec<PathBuf>) -> Self {
        Self {
            files,
            ..Self::default()
        }
    }

    /// 构造仅包含纯文本的载荷。
    #[must_use]
    pub fn from_text(text: impl Into<String>) -> Self {
        Self {
            text: Some(text.into()),
            ..Self::default()
        }
    }

    /// 构造包含 URL（同时写入文本回退）的载荷。
    #[must_use]
    pub fn from_url(url: impl Into<String>) -> Self {
        let url_str = url.into();
        Self {
            text: Some(url_str.clone()),
            url: Some(url_str),
            ..Self::default()
        }
    }
}

/// 将字符串编码为 Win32 `CF_UNICODETEXT`（UTF-16LE，单 NUL 终止）字节流。
///
/// # Errors
/// 当字符串包含内嵌 NUL 字符或超出 [`crate::clipboard::MAX_CLIPBOARD_BYTES`] 上限时返回 [`PlatformError::Window`]。
pub fn encode_cf_unicodetext(text: &str) -> Result<Vec<u8>, PlatformError> {
    if text.len() > crate::clipboard::MAX_CLIPBOARD_BYTES {
        return Err(PlatformError::Window(
            "CF_UNICODETEXT payload exceeds maximum clipboard size".to_string(),
        ));
    }
    if text.contains('\0') {
        return Err(PlatformError::Window(
            "CF_UNICODETEXT payload must not contain interior NUL characters".to_string(),
        ));
    }
    let mut bytes = Vec::with_capacity((text.len().saturating_add(1)).saturating_mul(2));
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes.extend_from_slice(&0u16.to_le_bytes());
    Ok(bytes)
}

/// 从 Win32 `CF_UNICODETEXT`（UTF-16LE）字节流解码文本，遇首个 `0x0000` 终止。
///
/// # Errors
/// 当输入字节长度为奇数或超出最大剪贴板 UTF-16 载荷上限时返回 [`PlatformError::Window`]。
pub fn decode_cf_unicodetext(bytes: &[u8]) -> Result<String, PlatformError> {
    let max_utf16_bytes = crate::clipboard::MAX_CLIPBOARD_BYTES.saturating_mul(2);
    if bytes.len() > max_utf16_bytes {
        return Err(PlatformError::Window(
            "CF_UNICODETEXT payload exceeds maximum clipboard size".to_string(),
        ));
    }
    if bytes.is_empty() {
        return Ok(String::new());
    }
    if bytes.len() % 2 != 0 {
        return Err(PlatformError::Window(
            "CF_UNICODETEXT payload byte length must be even".to_string(),
        ));
    }
    let units = bytes
        .chunks_exact(2)
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .take_while(|&unit| unit != 0);
    let mut out = String::with_capacity((bytes.len() / 2).min(4096));
    for ch in char::decode_utf16(units) {
        out.push(ch.unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    Ok(out)
}

#[inline]
fn starts_with_ascii_case(text: &str, prefix: &[u8]) -> bool {
    text.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

/// 判断字符串是否符合常见 URL 方案前缀（用于 `CF_UNICODETEXT` 向 `Url` 回退识别）。
#[must_use]
pub fn looks_like_url(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return false;
    }
    starts_with_ascii_case(trimmed, b"https://")
        || starts_with_ascii_case(trimmed, b"http://")
        || starts_with_ascii_case(trimmed, b"file://")
        || starts_with_ascii_case(trimmed, b"ftp://")
        || starts_with_ascii_case(trimmed, b"mailto:")
}

/// 将 URL 编码为 Windows `UniformResourceLocatorW`（UTF-16LE 单 NUL 终止）字节流。
///
/// # Errors
/// 当 URL 为空、不含合法方案或包含内嵌 NUL 时返回 [`PlatformError::Window`]。
pub fn encode_uniform_resource_locator_w(url: &str) -> Result<Vec<u8>, PlatformError> {
    let trimmed = url.trim();
    if !looks_like_url(trimmed) {
        return Err(PlatformError::Window(
            "UniformResourceLocatorW payload must be a valid URL".to_string(),
        ));
    }
    encode_cf_unicodetext(trimmed)
}

/// 从 Windows `UniformResourceLocatorW` 字节流解码 URL。
///
/// # Errors
/// 当字节流格式非法或解码结果不是合法 URL 时返回 [`PlatformError::Window`]。
pub fn decode_uniform_resource_locator_w(bytes: &[u8]) -> Result<String, PlatformError> {
    let decoded = decode_cf_unicodetext(bytes)?;
    let trimmed = decoded.trim();
    if !looks_like_url(trimmed) {
        return Err(PlatformError::Window(
            "UniformResourceLocatorW payload does not contain a valid URL".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

/// 优先从 `UniformResourceLocatorW` 解析 URL，缺失时回退至 `CF_UNICODETEXT` 自动识别。
#[must_use]
pub fn extract_url_with_text_fallback(
    url_w_bytes: Option<&[u8]>,
    unicode_text_bytes: Option<&[u8]>,
) -> Option<String> {
    if let Some(raw) = url_w_bytes {
        if let Ok(url) = decode_uniform_resource_locator_w(raw) {
            return Some(url);
        }
    }
    if let Some(raw) = unicode_text_bytes {
        if let Ok(text) = decode_cf_unicodetext(raw) {
            let trimmed = text.trim();
            if looks_like_url(trimmed) {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// 本进程内文件拖拽直通路由的目标分类。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum InProcessDragRoute {
    /// 指针位于发起拖拽的同一窗口上方（同窗同 Tab 或同窗跨 Tab 悬停切页）。
    SameWindow { window_hwnd: isize },
    /// 指针位于本进程的另一扇未被第三方遮挡的窗口上方（跨窗口直通）。
    CrossWindow {
        source_hwnd: isize,
        target_hwnd: isize,
    },
    /// 指针已离开本应用窗口或位于第三方遮挡窗口上方，应转交跨程序 OLE 通道。
    External {
        target_hwnd: Option<isize>,
        target_process_id: Option<u32>,
    },
}

/// 本进程内文件拖拽释放后交付给目标窗口的直通载荷。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InProcessDragDropResult {
    /// 发起拖拽的源窗口句柄。
    pub source_hwnd: isize,
    /// 接收释放的目标窗口句柄。
    pub target_hwnd: isize,
    /// 释放时的屏幕物理坐标。
    pub cursor_screen: (i32, i32),
    /// 释放时的修饰键状态。
    pub modifiers: Modifiers,
    /// 完整多形态拖拽载荷。
    pub payload: PlatformDragPayload,
}

/// 本进程内文件拖拽直通状态机（`In-Process Fast Path`）。
///
/// 无论当前进程运行在管理员还是非管理员权限下，只要指针停留在未被第三方遮挡的本应用窗口上，
/// 均经本状态机保持 100% 完整实时路径、悬停切页与 `HoldGate` 零降级；仅当指针离开本应用窗口
/// 进入第三方外部窗口或桌面空白区时，才标记需要切入跨程序 OLE 外拖。
#[derive(Clone, Debug, Default)]
pub struct InProcessFileDragSession {
    active: bool,
    source_hwnd: isize,
    payload: PlatformDragPayload,
    allowed_effect_mask: u32,
    route: Option<InProcessDragRoute>,
    cursor_screen: (i32, i32),
    modifiers: Modifiers,
    hold_gate_armed: bool,
    /// 上层防误触守卫（`DragGuardSession::can_start_outbound_external_drag`）是否已放行系统级外拖交棒。
    outbound_guard_allowed: bool,
    external_ole_handed_off: bool,
}

impl InProcessFileDragSession {
    /// 创建空闲态直通路由会话。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 在源窗口上启动一次进程内文件拖拽直通会话。
    pub fn begin(
        &mut self,
        source_hwnd: isize,
        payload: PlatformDragPayload,
        allowed_effect_mask: u32,
        cursor_screen: (i32, i32),
    ) -> bool {
        if source_hwnd == 0 || payload.is_empty() {
            return false;
        }
        self.active = true;
        self.source_hwnd = source_hwnd;
        self.payload = payload;
        self.allowed_effect_mask = allowed_effect_mask;
        self.route = Some(InProcessDragRoute::SameWindow {
            window_hwnd: source_hwnd,
        });
        self.cursor_screen = cursor_screen;
        self.modifiers = Modifiers::default();
        self.hold_gate_armed = false;
        self.outbound_guard_allowed = true;
        self.external_ole_handed_off = false;
        true
    }

    /// 以防误触外拖门控初始闭锁态启动进程内文件拖拽直通会话。
    ///
    /// 须待上层 `DragGuardSession::can_start_outbound_external_drag` 返回 `true` 并同步
    /// [`Self::set_outbound_guard_allowed`] 后，才允许交棒系统级 OLE `DoDragDrop`。
    pub fn begin_guarded(
        &mut self,
        source_hwnd: isize,
        payload: PlatformDragPayload,
        allowed_effect_mask: u32,
        cursor_screen: (i32, i32),
    ) -> bool {
        let ok = self.begin(source_hwnd, payload, allowed_effect_mask, cursor_screen);
        if ok {
            self.outbound_guard_allowed = false;
        }
        ok
    }

    /// 基于最新屏幕坐标、修饰键与 OS 真实 Z 序探测结果更新当前直通路由。
    pub fn update_pointer(
        &mut self,
        cursor_screen: (i32, i32),
        modifiers: Modifiers,
        z_hit: &ZOrderHitTarget,
    ) -> Option<InProcessDragRoute> {
        if !self.active {
            return None;
        }
        self.cursor_screen = cursor_screen;
        self.modifiers = modifiers;

        let route = match *z_hit {
            ZOrderHitTarget::AppWindow { hwnd, .. } if hwnd == self.source_hwnd => {
                InProcessDragRoute::SameWindow { window_hwnd: hwnd }
            }
            ZOrderHitTarget::AppWindow { hwnd, .. } => InProcessDragRoute::CrossWindow {
                source_hwnd: self.source_hwnd,
                target_hwnd: hwnd,
            },
            ZOrderHitTarget::ExternalWindow {
                hwnd, process_id, ..
            } => InProcessDragRoute::External {
                target_hwnd: Some(hwnd),
                target_process_id: Some(process_id),
            },
            ZOrderHitTarget::DesktopBlank | ZOrderHitTarget::Unsupported => {
                InProcessDragRoute::External {
                    target_hwnd: None,
                    target_process_id: None,
                }
            }
        };
        self.route = Some(route);
        Some(route)
    }

    /// 经可注入的 [`PlatformDragProbe`] 探测当前坐标顶层窗口并更新直通路由。
    pub fn update_pointer_with_probe<P: PlatformDragProbe + ?Sized>(
        &mut self,
        probe: &P,
        cursor_screen: (i32, i32),
        modifiers: Modifiers,
        filter: &ZOrderProbeFilter,
    ) -> Option<InProcessDragRoute> {
        let z_hit = probe.probe_topmost_window_at_point(cursor_screen.0, cursor_screen.1, filter);
        self.update_pointer(cursor_screen, modifiers, &z_hit)
    }

    /// 同步上层 `HoldGate` 武装状态（例如按住修饰键切换复制/移动预览时防止过早切出）。
    pub fn set_hold_gate_armed(&mut self, armed: bool) {
        self.hold_gate_armed = armed;
    }

    /// 同步上层 `DragGuardSession::can_start_outbound_external_drag` 延迟外拖交棒门控状态。
    pub fn set_outbound_guard_allowed(&mut self, allowed: bool) {
        self.outbound_guard_allowed = allowed;
    }

    /// 返回当前是否已获上层防误触守卫批准进行系统级外拖交棒。
    #[must_use]
    pub const fn is_outbound_guard_allowed(&self) -> bool {
        self.outbound_guard_allowed
    }

    /// 当前是否处于活跃进程内直通会话中。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// 当前路由结果。
    #[must_use]
    pub const fn current_route(&self) -> Option<InProcessDragRoute> {
        self.route
    }

    /// 当前会话载荷引用。
    #[must_use]
    pub const fn payload(&self) -> &PlatformDragPayload {
        &self.payload
    }

    /// 当前会话允许的 `DROPEFFECT_*` 位掩码。
    #[must_use]
    pub const fn allowed_effect_mask(&self) -> u32 {
        self.allowed_effect_mask
    }

    /// Returns `true` only when the pointer is confirmed to land on a non-process third-party
    /// window (`target_hwnd: Some(_)`), `HoldGate` is not armed, and OLE has not yet been handed off.
    /// Inter-window gaps (`ZOrderHitTarget::DesktopBlank`, `target_hwnd: None`) stay in-process and do not
    /// trigger OLE `DoDragDrop`.
    #[must_use]
    pub const fn should_handoff_to_external_ole(&self) -> bool {
        self.should_handoff_to_external_ole_with_guard(self.outbound_guard_allowed)
    }

    /// 结合上层 `DragGuardSession::can_start_outbound_external_drag` 显式门控结果判定是否允许交棒 OLE。
    #[must_use]
    pub const fn should_handoff_to_external_ole_with_guard(
        &self,
        guard_allows_outbound: bool,
    ) -> bool {
        self.active
            && guard_allows_outbound
            && !self.hold_gate_armed
            && !self.external_ole_handed_off
            && matches!(
                self.route,
                Some(InProcessDragRoute::External {
                    target_hwnd: Some(_),
                    ..
                })
            )
    }

    /// 标记本次会话已交由系统 OLE `DoDragDrop` 接管。
    pub fn mark_external_ole_handed_off(&mut self) {
        self.external_ole_handed_off = true;
    }

    /// 在本应用窗口内释放指针，提交并返回直通落点载荷；若当前位于外部区域则返回 `None`。
    pub fn finish_drop(&mut self) -> Option<InProcessDragDropResult> {
        if !self.active {
            return None;
        }
        let target_hwnd = match self.route {
            Some(InProcessDragRoute::SameWindow { window_hwnd }) => Some(window_hwnd),
            Some(InProcessDragRoute::CrossWindow { target_hwnd, .. }) => Some(target_hwnd),
            _ => None,
        };
        let source_hwnd = self.source_hwnd;
        let cursor_screen = self.cursor_screen;
        let modifiers = self.modifiers;
        let payload = core::mem::take(&mut self.payload);
        self.reset();

        target_hwnd.map(|target_hwnd| InProcessDragDropResult {
            source_hwnd,
            target_hwnd,
            cursor_screen,
            modifiers,
            payload,
        })
    }

    /// 取消当前进程内拖拽会话并清理全部状态。
    pub fn cancel(&mut self) {
        self.reset();
    }

    fn reset(&mut self) {
        self.active = false;
        self.source_hwnd = 0;
        self.payload = PlatformDragPayload::default();
        self.allowed_effect_mask = 0;
        self.route = None;
        self.hold_gate_armed = false;
        self.outbound_guard_allowed = false;
        self.external_ole_handed_off = false;
    }
}

/// 跨程序外拖时外部目标拒绝接收的结构化原因（直接驱动 `DragFeedbackHud`）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExternalDropRejectReason {
    /// UIPI 权限隔离：当前进程完整性级别低于外部目标（例如非管理员拖向管理员窗口），系统强制禁止投递。
    UipiElevationBlocked,
    /// 外部目标明确拒绝当前拖拽载荷（光标显示 `IDC_NO` 或协商效果为 `DROPEFFECT_NONE`）。
    TargetRejected,
}

/// 跨程序外拖期间每 30ms 采样得到的外部目标反馈快照。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalDragFeedback {
    /// 当前命中的外部目标窗口句柄（若在桌面空白区或本应用窗口上方则为 `None`）。
    pub target_hwnd: Option<isize>,
    /// 外部目标进程 ID。
    pub target_process_id: Option<u32>,
    /// 外部目标进程可执行文件名（如 `explorer.exe`）。
    pub target_process_name: Option<String>,
    /// 外部目标进程的完整性级别。
    pub target_integrity: ProcessIntegrityLevel,
    /// 系统光标当前是否为禁止图标（`IDC_NO`）。
    pub cursor_is_no_drop: bool,
    /// OLE `GiveFeedback` 协商后的有效拖放动作。
    pub negotiated_effect: FileDragEffect,
    /// 若不可投递，给出明确原因；可投递时为 `None`。
    pub reject_reason: Option<ExternalDropRejectReason>,
}

/// 纯逻辑判定跨程序外拖反馈状态与 UIPI 禁止原因。
#[must_use]
pub fn classify_external_drag_feedback(
    source_integrity: ProcessIntegrityLevel,
    target_hwnd: Option<isize>,
    target_process_id: Option<u32>,
    target_process_name: Option<String>,
    target_integrity: ProcessIntegrityLevel,
    cursor_is_no_drop: bool,
    negotiated_effect: FileDragEffect,
) -> ExternalDragFeedback {
    let blocked_or_none = cursor_is_no_drop || negotiated_effect == FileDragEffect::None;
    let reject_reason = if target_hwnd.is_some()
        && source_integrity.is_uipi_blocked_targeting(target_integrity)
        && blocked_or_none
    {
        Some(ExternalDropRejectReason::UipiElevationBlocked)
    } else if target_hwnd.is_some() && blocked_or_none {
        Some(ExternalDropRejectReason::TargetRejected)
    } else {
        None
    };

    ExternalDragFeedback {
        target_hwnd,
        target_process_id,
        target_process_name,
        target_integrity,
        cursor_is_no_drop,
        negotiated_effect,
        reject_reason,
    }
}

/// 跨程序拖入通道的权限分流策略。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum InboundDropStrategy {
    /// 非管理员进程：注册原生 OLE `IDropTarget` 接收文件/文本/URL 拖入与实时悬停。
    NativeOleDropTarget,
    /// 管理员进程：放行 `ChangeWindowMessageFilterEx(WM_DROPFILES / WM_COPYDATA / 0x0049)`
    /// 并调用 `RevokeDragDrop()` 触发降级，同时启用 30ms 双门禁非侵入式悬停轮询。
    ElevatedWmDropFilesFallback,
}

/// 按当前进程权限选择跨程序拖入通道策略。
#[must_use]
pub const fn select_inbound_drop_strategy(elevation: ProcessElevationLevel) -> InboundDropStrategy {
    match elevation {
        ProcessElevationLevel::Elevated => InboundDropStrategy::ElevatedWmDropFilesFallback,
        ProcessElevationLevel::Standard | ProcessElevationLevel::Unknown => {
            InboundDropStrategy::NativeOleDropTarget
        }
    }
}

/// 管理员模式下 30ms 非侵入式外部悬停轮询的双门禁状态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ElevatedHoverPollGate {
    /// 鼠标左键是否在本应用窗口内部按下（为 `true` 时禁止外部悬停轮询）。
    pub mouse_down_inside: bool,
    /// 进程级 `ActiveDragKind` 是否处于激活态（为 `true` 时禁止外部悬停轮询）。
    pub internal_drag_active: bool,
}

impl ElevatedHoverPollGate {
    /// 双门禁全部放行（`mouse_down_inside == false && ActiveDragKind == None`）时返回 `true`。
    #[must_use]
    pub const fn allows_poll(self) -> bool {
        !self.mouse_down_inside && !self.internal_drag_active
    }
}

/// 管理员模式非侵入式外部悬停轮询的单次只读采样输入。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ElevatedHoverSample {
    /// 当前采样时间戳。
    pub now: Instant,
    /// 双门禁状态。
    pub gate: ElevatedHoverPollGate,
    /// 操作系统全局鼠标左键当前是否处于按下态（`GetAsyncKeyState(VK_LBUTTON) < 0`）。
    pub left_button_down: bool,
    /// 经真实 OS Z 序探测后指针命中的本应用目标窗口句柄（被第三方遮挡或在窗外时为 `None`）。
    pub cursor_over_app_window: Option<isize>,
    /// 当前指针屏幕物理坐标。
    pub cursor_screen: (i32, i32),
}

/// 管理员模式 30ms 非侵入式外部悬停轮询的状态转换输出。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ElevatedHoverTransition {
    /// 未达到轮询周期或悬停状态未发生变化。
    None,
    /// 检测到外部拖拽进入本应用窗口上方。
    HoverEntered {
        target_hwnd: isize,
        cursor_screen: (i32, i32),
    },
    /// 外部拖拽正在本应用窗口上方移动或切入另一扇本应用窗口。
    HoverMoved {
        target_hwnd: isize,
        cursor_screen: (i32, i32),
    },
    /// 外部拖拽已离开本应用窗口、松手释放或被双门禁静默。
    HoverLeft { previous_hwnd: isize },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ElevatedHoverArmState {
    /// Must observe `left_button_down == false` while the gate is open before arming.
    WaitForRelease,
    /// Gate is open and left button is released; ready to arm on an outside press.
    Idle,
    /// Left button was pressed outside app windows; entering an app window emits `HoverEntered`.
    ArmedExternal,
}

/// Dual-gated 30ms non-intrusive external hover polling state machine for elevated mode.
#[derive(Clone, Debug)]
pub struct ElevatedDropHoverPoller {
    poll_interval: Duration,
    last_poll: Option<Instant>,
    active_hwnd: Option<isize>,
    last_cursor: (i32, i32),
    arm_state: ElevatedHoverArmState,
}

impl Default for ElevatedDropHoverPoller {
    fn default() -> Self {
        Self::new()
    }
}

impl ElevatedDropHoverPoller {
    /// Creates a hover poller with the default 30ms throttle interval.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            poll_interval: ELEVATED_HOVER_POLL_INTERVAL,
            last_poll: None,
            active_hwnd: None,
            last_cursor: (0, 0),
            arm_state: ElevatedHoverArmState::WaitForRelease,
        }
    }

    /// Creates a hover poller with a custom throttle interval.
    #[must_use]
    pub const fn with_interval(poll_interval: Duration) -> Self {
        Self {
            poll_interval,
            last_poll: None,
            active_hwnd: None,
            last_cursor: (0, 0),
            arm_state: ElevatedHoverArmState::WaitForRelease,
        }
    }

    /// Returns the currently hovered target window handle, if any.
    #[must_use]
    pub const fn active_hover_hwnd(&self) -> Option<isize> {
        self.active_hwnd
    }

    /// Clears active hover state after `WM_DROPFILES` delivery and waits for button release.
    pub fn clear_on_drop(&mut self) -> Option<isize> {
        self.arm_state = ElevatedHoverArmState::WaitForRelease;
        self.active_hwnd.take()
    }

    /// Advances the non-intrusive hover state machine with one sample.
    ///
    /// - When the dual gate blocks polling, the poller resets to `WaitForRelease` and immediately
    ///   emits `HoverLeft` if a hover was active.
    /// - When the left button is released while the gate is open, the poller enters `Idle` and
    ///   immediately emits `HoverLeft` if a hover was active.
    /// - A new `HoverEntered` transition requires first observing `left_button_down == true`
    ///   outside all app windows (`cursor_over_app_window.is_none()`) from `Idle`, then moving
    ///   into an app window while the left button stays pressed.
    pub fn step(&mut self, sample: ElevatedHoverSample) -> ElevatedHoverTransition {
        if !sample.gate.allows_poll() {
            self.arm_state = ElevatedHoverArmState::WaitForRelease;
            if let Some(prev) = self.active_hwnd.take() {
                self.last_poll = Some(sample.now);
                return ElevatedHoverTransition::HoverLeft {
                    previous_hwnd: prev,
                };
            }
            return ElevatedHoverTransition::None;
        }

        if !sample.left_button_down {
            self.arm_state = ElevatedHoverArmState::Idle;
            if let Some(prev) = self.active_hwnd.take() {
                self.last_poll = Some(sample.now);
                return ElevatedHoverTransition::HoverLeft {
                    previous_hwnd: prev,
                };
            }
            return ElevatedHoverTransition::None;
        }

        if let Some(last) = self.last_poll {
            if sample.now.saturating_duration_since(last) < self.poll_interval {
                return ElevatedHoverTransition::None;
            }
        }
        self.last_poll = Some(sample.now);

        match self.arm_state {
            ElevatedHoverArmState::WaitForRelease => ElevatedHoverTransition::None,
            ElevatedHoverArmState::Idle => {
                if sample.cursor_over_app_window.is_none() {
                    self.arm_state = ElevatedHoverArmState::ArmedExternal;
                } else {
                    self.arm_state = ElevatedHoverArmState::WaitForRelease;
                }
                ElevatedHoverTransition::None
            }
            ElevatedHoverArmState::ArmedExternal => {
                match (self.active_hwnd, sample.cursor_over_app_window) {
                    (None, Some(hwnd)) => {
                        self.active_hwnd = Some(hwnd);
                        self.last_cursor = sample.cursor_screen;
                        ElevatedHoverTransition::HoverEntered {
                            target_hwnd: hwnd,
                            cursor_screen: sample.cursor_screen,
                        }
                    }
                    (Some(prev), Some(hwnd)) => {
                        if prev != hwnd || self.last_cursor != sample.cursor_screen {
                            self.active_hwnd = Some(hwnd);
                            self.last_cursor = sample.cursor_screen;
                            ElevatedHoverTransition::HoverMoved {
                                target_hwnd: hwnd,
                                cursor_screen: sample.cursor_screen,
                            }
                        } else {
                            ElevatedHoverTransition::None
                        }
                    }
                    (Some(prev), None) => {
                        self.active_hwnd = None;
                        ElevatedHoverTransition::HoverLeft {
                            previous_hwnd: prev,
                        }
                    }
                    (None, None) => ElevatedHoverTransition::None,
                }
            }
        }
    }

    /// 经可注入的 [`PlatformDragProbe`] 采样全局左键与 Z 序命中，并推进一次非侵入式悬停轮询。
    pub fn step_with_probe<P: PlatformDragProbe + ?Sized>(
        &mut self,
        probe: &P,
        now: Instant,
        gate: ElevatedHoverPollGate,
        filter: &ZOrderProbeFilter,
    ) -> ElevatedHoverTransition {
        let (left_button_down, cursor_over_app_window, cursor_screen) =
            probe.sample_elevated_drag_hover(filter);
        self.step(ElevatedHoverSample {
            now,
            gate,
            left_button_down,
            cursor_over_app_window,
            cursor_screen,
        })
    }
}

/// 可注入的高层平台拖拽权限、Z 序与悬停探测接缝（ADR-0052）。
///
/// 生产环境使用 [`NativePlatformDragProbe`] 透传系统原生查询；
/// 无窗虚拟桌面宿主与跨权限测试使用 [`VirtualPlatformDnD`] 编程注入权限、光标、
/// 第三方遮挡窗与外部目标反馈，在不依赖真实 OS 窗口的前提下全链路驱动 `drag_bridge`。
pub trait PlatformDragProbe: Send + Sync {
    /// 查询当前进程是否以管理员权限运行。
    fn current_process_elevation(&self) -> ProcessElevationLevel;

    /// 查询当前进程的强制完整性级别。
    fn current_process_integrity(&self) -> ProcessIntegrityLevel;

    /// 探测指定屏幕物理坐标处的最顶层有效实体窗口（防穿透第三方遮挡窗）。
    fn probe_topmost_window_at_point(
        &self,
        screen_x: i32,
        screen_y: i32,
        filter: &ZOrderProbeFilter,
    ) -> ZOrderHitTarget;

    /// 执行一次跨程序外拖外部目标探测（采样目标窗口、进程名、禁止光标与 UIPI 完整性级别）。
    fn probe_external_drag_feedback(
        &self,
        cursor_screen: (i32, i32),
        source_integrity: ProcessIntegrityLevel,
        negotiated_effect: FileDragEffect,
        filter: &ZOrderProbeFilter,
    ) -> ExternalDragFeedback;

    /// 管理员模式下执行一次只读非侵入式全局左键与 Z 序采样。
    ///
    /// 返回 `(left_button_down, hovered_app_hwnd, cursor_screen)`。
    fn sample_elevated_drag_hover(
        &self,
        filter: &ZOrderProbeFilter,
    ) -> (bool, Option<isize>, (i32, i32));

    /// 尝试按真实 OS Z 序自顶向下枚举顶层窗口快照；不支持跨进程探测的平台返回 `None`。
    fn enumerate_top_level_windows_z_order(&self) -> Option<Vec<TopLevelWindowEntry>> {
        None
    }

    /// 按当前进程权限计算跨程序拖入通道策略（默认透传 [`select_inbound_drop_strategy`]）。
    fn inbound_drop_strategy(&self) -> InboundDropStrategy {
        select_inbound_drop_strategy(self.current_process_elevation())
    }
}

/// 生产环境默认平台拖拽探测实现，100% 透传现有原生平台查询函数（零回归）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct NativePlatformDragProbe;

impl PlatformDragProbe for NativePlatformDragProbe {
    fn current_process_elevation(&self) -> ProcessElevationLevel {
        current_process_elevation()
    }

    fn current_process_integrity(&self) -> ProcessIntegrityLevel {
        current_process_integrity()
    }

    fn probe_topmost_window_at_point(
        &self,
        screen_x: i32,
        screen_y: i32,
        filter: &ZOrderProbeFilter,
    ) -> ZOrderHitTarget {
        crate::z_order::probe_topmost_window_at_point(screen_x, screen_y, filter)
    }

    fn probe_external_drag_feedback(
        &self,
        cursor_screen: (i32, i32),
        source_integrity: ProcessIntegrityLevel,
        negotiated_effect: FileDragEffect,
        filter: &ZOrderProbeFilter,
    ) -> ExternalDragFeedback {
        probe_external_drag_feedback(cursor_screen, source_integrity, negotiated_effect, filter)
    }

    fn sample_elevated_drag_hover(
        &self,
        filter: &ZOrderProbeFilter,
    ) -> (bool, Option<isize>, (i32, i32)) {
        sample_elevated_drag_hover(filter)
    }

    fn enumerate_top_level_windows_z_order(&self) -> Option<Vec<TopLevelWindowEntry>> {
        crate::z_order::try_enumerate_top_level_windows_z_order()
    }
}

pub use crate::virtual_dnd::{
    PlatformDragCategory, PlatformDragInterrupt, PlatformDragInterruptAction,
    VIRTUAL_EXTERNAL_OCCLUDER_HWND, VIRTUAL_EXTERNAL_OCCLUDER_PID, VirtualExternalDropEvent,
    VirtualExternalTarget, VirtualPlatformDnD, evaluate_drag_interrupt,
};

/// 查询当前进程是否以管理员权限运行（非 Windows 返回 [`ProcessElevationLevel::Unknown`]）。
#[must_use]
pub fn current_process_elevation() -> ProcessElevationLevel {
    #[cfg(windows)]
    {
        win32::current_process_elevation()
    }
    #[cfg(not(windows))]
    {
        ProcessElevationLevel::Unknown
    }
}

/// 查询当前进程的强制完整性级别（非 Windows 返回 [`ProcessIntegrityLevel::Unknown`]）。
#[must_use]
pub fn current_process_integrity() -> ProcessIntegrityLevel {
    #[cfg(windows)]
    {
        win32::current_process_integrity()
    }
    #[cfg(not(windows))]
    {
        ProcessIntegrityLevel::Unknown
    }
}

/// 执行一次跨程序外拖外部目标探测（采样 Z 序外部窗口、进程名、`GetCursorInfo(IDC_NO)` 与 UIPI 完整性级别）。
///
/// 非 Windows 平台返回空目标反馈。
#[must_use]
pub fn probe_external_drag_feedback(
    cursor_screen: (i32, i32),
    source_integrity: ProcessIntegrityLevel,
    negotiated_effect: FileDragEffect,
    filter: &ZOrderProbeFilter,
) -> ExternalDragFeedback {
    #[cfg(windows)]
    {
        win32::probe_external_drag_feedback(
            cursor_screen,
            source_integrity,
            negotiated_effect,
            filter,
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (cursor_screen, filter);
        classify_external_drag_feedback(
            source_integrity,
            None,
            None,
            None,
            ProcessIntegrityLevel::Unknown,
            false,
            negotiated_effect,
        )
    }
}

/// 管理员模式下执行一次只读非侵入式全局按键与 Z 序采样。
///
/// 返回 `(left_button_down, hovered_app_hwnd, cursor_screen)`。非 Windows 平台返回 `(false, None, (0, 0))`。
#[must_use]
pub fn sample_elevated_drag_hover(filter: &ZOrderProbeFilter) -> (bool, Option<isize>, (i32, i32)) {
    #[cfg(windows)]
    {
        win32::sample_elevated_drag_hover(filter)
    }
    #[cfg(not(windows))]
    {
        let _ = filter;
        (false, None, (0, 0))
    }
}

/// 将窗口客户区物理像素坐标按窗口 DPI 缩放比换算为逻辑坐标。
///
/// 缩放比非有限或 `<= 0.0` 时安全回退为 `1.0`。
#[must_use]
pub fn physical_client_to_logical(client_x: i32, client_y: i32, scale_factor: f64) -> (f32, f32) {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    (
        (f64::from(client_x) / scale) as f32,
        (f64::from(client_y) / scale) as f32,
    )
}

/// 将屏幕物理像素坐标相对于窗口客户区原点换算为窗口逻辑坐标。
#[must_use]
pub fn screen_physical_to_client_logical(
    screen_x: i32,
    screen_y: i32,
    client_origin_x: i32,
    client_origin_y: i32,
    scale_factor: f64,
) -> (f32, f32) {
    physical_client_to_logical(
        screen_x.saturating_sub(client_origin_x),
        screen_y.saturating_sub(client_origin_y),
        scale_factor,
    )
}

/// Hit-tests candidate in-process windows in unified virtual desktop physical pixel coordinates
/// and converts the pointer into the matched window's client-local logical coordinates using its
/// own Per-Monitor DPI v2 `scale_factor`.
#[must_use]
pub fn virtual_desktop_hit_to_client_logical(
    windows_in_z_order: &[(u64, crate::ScreenRect, f64)],
    screen_x: i32,
    screen_y: i32,
) -> Option<(u64, (f32, f32))> {
    for &(id, rect, scale_factor) in windows_in_z_order {
        let max_x = rect
            .x
            .saturating_add(i32::try_from(rect.width).unwrap_or(i32::MAX));
        let max_y = rect
            .y
            .saturating_add(i32::try_from(rect.height).unwrap_or(i32::MAX));
        if screen_x >= rect.x && screen_x < max_x && screen_y >= rect.y && screen_y < max_y {
            let local =
                screen_physical_to_client_logical(screen_x, screen_y, rect.x, rect.y, scale_factor);
            return Some((id, local));
        }
    }
    None
}

/// 将 Win32 OLE `grfKeyState` 位掩码（`MK_SHIFT` / `MK_CONTROL` / `MK_ALT`）映射为 [`crate::window::Modifiers`]。
#[must_use]
pub const fn modifiers_from_ole_key_state(
    key_state: u32,
    meta_pressed: bool,
) -> crate::window::Modifiers {
    // Win32 常量：MK_SHIFT = 0x0004, MK_CONTROL = 0x0008, MK_ALT = 0x0020。
    crate::window::Modifiers {
        shift: (key_state & 0x0004) != 0,
        control: (key_state & 0x0008) != 0,
        alt: (key_state & 0x0020) != 0,
        meta: meta_pressed,
    }
}

/// 协商 Win32 OLE `IDropTarget` 的有效拖放动作位掩码（`DROPEFFECT_*`）。
///
/// 遵循桌面标准修饰键语义：
/// - 载荷为空时固定返回 [`DROPEFFECT_NONE_MASK`]；
/// - 按住 `Alt` 或 `Ctrl+Shift` 时优先返回 [`DROPEFFECT_LINK_MASK`]（若允许）；
/// - 仅按住 `Ctrl` 时优先返回 [`DROPEFFECT_COPY_MASK`]（若允许）；
/// - 仅按住 `Shift` 时优先返回 [`DROPEFFECT_MOVE_MASK`]（若允许）；
/// - 无修饰键（或所请求效果不在允许集合内）时，优先尊重默认移动意图
///   （`MOVE` -> `COPY` -> `LINK` -> `NONE`），并自动剥离非标准高位掩码。
#[must_use]
pub const fn negotiate_ole_effect_mask(
    allowed_mask: u32,
    key_state: u32,
    has_payload: bool,
) -> u32 {
    if !has_payload {
        return DROPEFFECT_NONE_MASK;
    }
    let allow_copy = (allowed_mask & DROPEFFECT_COPY_MASK) != 0;
    let allow_move = (allowed_mask & DROPEFFECT_MOVE_MASK) != 0;
    let allow_link = (allowed_mask & DROPEFFECT_LINK_MASK) != 0;
    let mods = modifiers_from_ole_key_state(key_state, false);

    if (mods.alt || (mods.control && mods.shift)) && allow_link {
        DROPEFFECT_LINK_MASK
    } else if mods.control && !mods.shift && allow_copy {
        DROPEFFECT_COPY_MASK
    } else if allow_move {
        DROPEFFECT_MOVE_MASK
    } else if allow_copy {
        DROPEFFECT_COPY_MASK
    } else if allow_link {
        DROPEFFECT_LINK_MASK
    } else {
        DROPEFFECT_NONE_MASK
    }
}

/// 跨平台外部拖放的单一协商结果效果。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DropEffect {
    /// 拒绝投放（光标显示禁止态）。
    #[default]
    None,
    /// 复制（目标创建副本，不删除源）。
    Copy,
    /// 移动（同卷优化移动或源删除）。
    Move,
    /// 创建快捷方式/符号链接。
    Link,
}

impl DropEffect {
    /// 转换为 Win32 OLE `DROPEFFECT_*` 位掩码。
    #[must_use]
    pub const fn to_win32_mask(self) -> u32 {
        match self {
            Self::None => DROPEFFECT_NONE_MASK,
            Self::Copy => DROPEFFECT_COPY_MASK,
            Self::Move => DROPEFFECT_MOVE_MASK,
            Self::Link => DROPEFFECT_LINK_MASK,
        }
    }

    /// 从 Win32 OLE `DROPEFFECT_*` 单一位解析 [`DropEffect`]（多位置位时按 `Copy > Move > Link` 解析）。
    #[must_use]
    pub const fn from_win32_mask(mask: u32) -> Option<Self> {
        if (mask & DROPEFFECT_COPY_MASK) != 0 {
            Some(Self::Copy)
        } else if (mask & DROPEFFECT_MOVE_MASK) != 0 {
            Some(Self::Move)
        } else if (mask & DROPEFFECT_LINK_MASK) != 0 {
            Some(Self::Link)
        } else {
            None
        }
    }

    /// 转换为对应的单位 [`DropEffectMask`]。
    #[must_use]
    pub const fn to_mask(self) -> DropEffectMask {
        match self {
            Self::None => DropEffectMask::NONE,
            Self::Copy => DropEffectMask::COPY,
            Self::Move => DropEffectMask::MOVE,
            Self::Link => DropEffectMask::LINK,
        }
    }
}

/// 跨平台拖放允许效果位掩码（对应 Windows `dwOKEffects` / Wayland `source_actions` / macOS mask）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct DropEffectMask(u8);

impl DropEffectMask {
    /// 空掩码（禁止任何投放动作）。
    pub const NONE: Self = Self(0);
    /// 允许复制（`DROPEFFECT_COPY`）。
    pub const COPY: Self = Self(1 << 0);
    /// 允许移动（`DROPEFFECT_MOVE`）。
    pub const MOVE: Self = Self(1 << 1);
    /// 允许链接/快捷方式（`DROPEFFECT_LINK`）。
    pub const LINK: Self = Self(1 << 2);
    /// 源请求询问用户（Wayland `ask` / Windows 右键拖拽 / XDND `ask`）。
    pub const ASK: Self = Self(1 << 3);
    /// 标准三动作全集（`COPY | MOVE | LINK`）。
    pub const ALL: Self = Self((1 << 0) | (1 << 1) | (1 << 2));

    /// 按位截断构造掩码。
    #[must_use]
    pub const fn from_bits_truncate(bits: u8) -> Self {
        Self(bits & 0x0F)
    }

    /// 返回底层位表示。
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// 掩码是否为空。
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// 当前掩码是否完整包含 `other` 中的所有置位。
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// 当前掩码是否允许指定 [`DropEffect`]。
    #[must_use]
    pub const fn contains_effect(self, effect: DropEffect) -> bool {
        match effect {
            DropEffect::None => false,
            DropEffect::Copy => self.contains(Self::COPY),
            DropEffect::Move => self.contains(Self::MOVE),
            DropEffect::Link => self.contains(Self::LINK),
        }
    }

    /// 计算与 `other` 的按位交集。
    #[must_use]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// 计算与 `other` 的按位并集。
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// 从 Win32 `dwOKEffects` 构造 [`DropEffectMask`]（自动剥离非标准高位）。
    #[must_use]
    pub const fn from_win32_mask(mask: u32) -> Self {
        let mut bits = 0u8;
        if (mask & DROPEFFECT_COPY_MASK) != 0 {
            bits |= Self::COPY.0;
        }
        if (mask & DROPEFFECT_MOVE_MASK) != 0 {
            bits |= Self::MOVE.0;
        }
        if (mask & DROPEFFECT_LINK_MASK) != 0 {
            bits |= Self::LINK.0;
        }
        Self(bits)
    }

    /// 转换为 Win32 `DROPEFFECT_*` 位掩码。
    #[must_use]
    pub const fn to_win32_mask(self) -> u32 {
        let mut out = DROPEFFECT_NONE_MASK;
        if self.contains(Self::COPY) {
            out |= DROPEFFECT_COPY_MASK;
        }
        if self.contains(Self::MOVE) {
            out |= DROPEFFECT_MOVE_MASK;
        }
        if self.contains(Self::LINK) {
            out |= DROPEFFECT_LINK_MASK;
        }
        out
    }

    /// 若标准三动作位中仅置位单一动作，则返回该 [`DropEffect`]；否则返回 `None`。
    #[must_use]
    pub const fn only_effect(self) -> Option<DropEffect> {
        let core = self.0 & Self::ALL.0;
        match core {
            0b001 => Some(DropEffect::Copy),
            0b010 => Some(DropEffect::Move),
            0b100 => Some(DropEffect::Link),
            _ => None,
        }
    }
}

impl core::ops::BitOr for DropEffectMask {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl core::ops::BitOrAssign for DropEffectMask {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl core::ops::BitAnd for DropEffectMask {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        self.intersection(rhs)
    }
}

impl core::ops::BitAndAssign for DropEffectMask {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

/// 跨进程外部拖入无修饰键时的默认动作策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ExternalDropPolicy {
    /// 跟随系统原生规则（同卷移动、跨卷复制，保留 `%TEMP%` 通用安全护栏）。
    #[default]
    FollowSystem,
    /// 跨进程外部拖入无修饰键时一律默认复制（按住 `Shift` 显式移动）。
    AlwaysCopy,
}

/// 投放目标在当前指针位置的能力声明（零 I/O 纯内存查表结果）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TargetDropCapabilities {
    /// 目标允许接受的动作集合（如可写目录为 `ALL`，只读/禁放区为 `NONE`）。
    pub allowed_effects: DropEffectMask,
    /// 源与目标是否位于同一存储卷（仅当 `COPY | MOVE` 均允许且无偏好时生效）。
    pub same_volume: bool,
}

impl Default for TargetDropCapabilities {
    fn default() -> Self {
        Self {
            allowed_effects: DropEffectMask::ALL,
            same_volume: false,
        }
    }
}

impl TargetDropCapabilities {
    /// 禁止投放目标（如只读视图或非落点 Chrome 区域）。
    #[must_use]
    pub const fn none() -> Self {
        Self {
            allowed_effects: DropEffectMask::NONE,
            same_volume: false,
        }
    }

    /// 仅支持复制的投放目标。
    #[must_use]
    pub const fn copy_only() -> Self {
        Self {
            allowed_effects: DropEffectMask::COPY,
            same_volume: false,
        }
    }

    /// 可写目录投放目标（支持 `COPY | MOVE | LINK`，并指定是否同卷）。
    #[must_use]
    pub const fn writable_folder(same_volume: bool) -> Self {
        Self {
            allowed_effects: DropEffectMask::ALL,
            same_volume,
        }
    }
}

/// 跨平台外部拖放协议上下文（无 OS 句柄依赖，供纯函数 [`negotiate_drop_effect`] 消费）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExternalDragContext {
    /// 拖拽源声明的允许效果位掩码（Windows `dwOKEffects` / Wayland `source_actions`）。
    pub allowed_effects: DropEffectMask,
    /// 拖拽源声明的首选默认效果（Windows `CFSTR_PREFERREDDROPEFFECT`）。
    pub preferred_effect: Option<DropEffect>,
    /// 实时键盘修饰键状态。
    pub modifiers: Modifiers,
    /// 是否为右键拖拽（Windows 需在 `DragEnter` / `DragOver` 捕获 `MK_RBUTTON` 并保留至 `Drop`）。
    pub is_right_drag: bool,
    /// 载荷是否为虚拟文件（`CFSTR_FILEDESCRIPTORW` 且无本地 `CF_HDROP` 路径）。
    pub is_virtual_files: bool,
    /// 源文件路径是否位于系统临时目录（`%TEMP%` 通用安全护栏）。
    pub is_from_temp_dir: bool,
}

/// 计算源允许掩码与目标能力的有效交集（虚拟文件强制收敛为仅 `COPY`）。
///
/// 供右键拖拽扩展菜单裁剪可用动作，以及 [`negotiate_drop_effect`] 前置交集复用。
#[must_use]
pub const fn effective_allowed_drop_effects(
    ctx: &ExternalDragContext,
    target_caps: TargetDropCapabilities,
) -> DropEffectMask {
    let mut allowed = ctx
        .allowed_effects
        .intersection(target_caps.allowed_effects)
        .intersection(DropEffectMask::ALL);
    if ctx.is_virtual_files {
        allowed = allowed.intersection(DropEffectMask::COPY);
    }
    allowed
}

/// 在无修饰键（或右键悬停预览）时根据精确 Windows Shell 优先级计算默认 [`DropEffect`]。
#[must_use]
const fn default_drop_effect_from_allowed(
    effective_allowed: DropEffectMask,
    ctx: &ExternalDragContext,
    target_caps: TargetDropCapabilities,
    policy: ExternalDropPolicy,
) -> DropEffect {
    if let Some(single) = effective_allowed.only_effect() {
        return single;
    }
    if let Some(preferred) = ctx.preferred_effect {
        if effective_allowed.contains_effect(preferred) {
            return preferred;
        }
    }
    if ctx.is_from_temp_dir && effective_allowed.contains_effect(DropEffect::Copy) {
        return DropEffect::Copy;
    }
    match policy {
        ExternalDropPolicy::AlwaysCopy => {
            if effective_allowed.contains_effect(DropEffect::Copy) {
                return DropEffect::Copy;
            }
        }
        ExternalDropPolicy::FollowSystem => {
            if target_caps.same_volume && effective_allowed.contains_effect(DropEffect::Move) {
                return DropEffect::Move;
            }
            if effective_allowed.contains_effect(DropEffect::Copy) {
                return DropEffect::Copy;
            }
        }
    }
    if effective_allowed.contains_effect(DropEffect::Copy) {
        DropEffect::Copy
    } else if effective_allowed.contains_effect(DropEffect::Move) {
        DropEffect::Move
    } else if effective_allowed.contains_effect(DropEffect::Link) {
        DropEffect::Link
    } else {
        DropEffect::None
    }
}

/// 纯 Rust 跨平台外部拖放效果协商引擎（严格遵循 Windows Shell 协议优先级）。
///
/// 优先级顺序：
/// 1. **能力交集硬前置**：`effective_allowed = ctx.allowed_effects & target_caps.allowed_effects`
///    （虚拟文件进一步 `& DropEffectMask::COPY`）；为空时返回 [`DropEffect::None`]；
/// 2. **右键拖拽**：只要 `effective_allowed` 非空即返回有效预览指示效果（绝不返回 `None`），
///    实际动作集合由 [`effective_allowed_drop_effects`] 交由右键菜单裁剪；
/// 3. **显式修饰键**：`Alt` 或 `Ctrl+Shift` → `Link`，`Ctrl` → `Copy`，`Shift` → `Move`；
///    若请求效果不在 `effective_allowed` 内，**严格返回 [`DropEffect::None`]**（绝不在仅复制源上静默降级）；
/// 4. **无修饰键默认**：单效果位直接命中 → 源 `preferred_effect` → `%TEMP%` 通用护栏降级 `Copy` →
///    [`ExternalDropPolicy::AlwaysCopy`] 降级 `Copy` → [`ExternalDropPolicy::FollowSystem`]
///    按同卷 `Move` / 跨卷 `Copy` 回落。
#[must_use]
pub const fn negotiate_drop_effect(
    ctx: &ExternalDragContext,
    target_caps: TargetDropCapabilities,
    policy: ExternalDropPolicy,
) -> DropEffect {
    let effective_allowed = effective_allowed_drop_effects(ctx, target_caps);
    if effective_allowed.is_empty() {
        return DropEffect::None;
    }

    if ctx.is_right_drag {
        return default_drop_effect_from_allowed(effective_allowed, ctx, target_caps, policy);
    }

    let requested = if ctx.modifiers.alt || (ctx.modifiers.control && ctx.modifiers.shift) {
        Some(DropEffect::Link)
    } else if ctx.modifiers.control {
        Some(DropEffect::Copy)
    } else if ctx.modifiers.shift {
        Some(DropEffect::Move)
    } else {
        None
    };

    if let Some(req) = requested {
        return if effective_allowed.contains_effect(req) {
            req
        } else {
            DropEffect::None
        };
    }

    default_drop_effect_from_allowed(effective_allowed, ctx, target_caps, policy)
}

/// 零 I/O 词法路径标准化辅助（统一 `/`、剥离尾部 `/` 与 Windows 扩展前缀，供 `%TEMP%` 护栏使用）。
fn normalize_lexical_path_for_prefix(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = raw
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| raw.strip_prefix(r"\\?\"))
        .unwrap_or(&raw);
    let mut normalized = stripped.replace('\\', "/");
    while normalized.len() > 1 && normalized.ends_with('/') {
        normalized.pop();
    }
    #[cfg(windows)]
    {
        normalized.make_ascii_lowercase();
    }
    normalized
}

/// 判断给定路径是否位于指定临时目录前缀下（纯词法零 I/O，按路径边界匹配避免前缀误伤）。
#[must_use]
pub fn is_path_under_dir_lexical(path: &Path, dir: &Path) -> bool {
    let norm_path = normalize_lexical_path_for_prefix(path);
    let norm_dir = normalize_lexical_path_for_prefix(dir);
    if norm_dir.is_empty() || norm_path.is_empty() {
        return false;
    }
    if norm_path == norm_dir {
        return true;
    }
    if let Some(rest) = norm_path.strip_prefix(&norm_dir) {
        return norm_dir == "/" || rest.starts_with('/');
    }
    false
}

/// 零 I/O 判断路径是否位于当前系统临时目录（`std::env::temp_dir()` 或 `TEMP`/`TMP`）。
#[must_use]
pub fn is_path_in_temp_dir(path: &Path) -> bool {
    let sys_temp = std::env::temp_dir();
    if is_path_under_dir_lexical(path, &sys_temp) {
        return true;
    }
    for key in ["TEMP", "TMP", "TMPDIR"] {
        if let Some(val) = std::env::var_os(key) {
            let dir = PathBuf::from(val);
            if !dir.as_os_str().is_empty() && is_path_under_dir_lexical(path, &dir) {
                return true;
            }
        }
    }
    false
}

/// 零 I/O 判断文件路径集合中是否存在位于系统临时目录的条目。
#[must_use]
pub fn is_any_path_in_temp_dir(paths: &[PathBuf]) -> bool {
    paths.iter().any(|p| is_path_in_temp_dir(p))
}

/// 按 `"PNG"` → `CF_DIBV5` → `CF_DIB` 优先级将原始字节解码为统一 [`PlatformImagePayload`]。
#[must_use]
pub fn extract_platform_image_from_bytes(
    png_bytes: Option<&[u8]>,
    dibv5_bytes: Option<&[u8]>,
    dib_bytes: Option<&[u8]>,
) -> Option<PlatformImagePayload> {
    if let Some(raw_png) = png_bytes
        && let Ok((width, height, _)) = crate::clipboard::decode_png_to_rgba(raw_png)
    {
        return Some(PlatformImagePayload {
            width,
            height,
            mime: crate::clipboard::IMAGE_PNG_MIME.to_string(),
            bytes: raw_png.to_vec(),
        });
    }
    for raw_dib in [dibv5_bytes, dib_bytes].into_iter().flatten() {
        if let Ok((width, height, rgba)) = crate::clipboard::decode_dib_to_rgba(raw_dib)
            && let Ok(encoded_png) = crate::clipboard::encode_rgba_to_png(width, height, &rgba)
        {
            return Some(PlatformImagePayload {
                width,
                height,
                mime: crate::clipboard::IMAGE_PNG_MIME.to_string(),
                bytes: encoded_png,
            });
        }
    }
    None
}

/// 跨程序入站拖放生命周期阶段。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum InboundDragPhase {
    /// 外部载荷正在窗口上方悬停或移动（`DragEnter` / `DragOver`）。
    #[default]
    Hover,
    /// 外部载荷已释放投递（`Drop` / `WM_DROPFILES`）。
    Drop,
    /// 外部载荷已离开窗口且未投递（`DragLeave`）。
    Leave,
}

/// 单一权威跨程序入站拖放事件（完整携带 OS 协议上下文与多形态载荷）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InboundDragEvent {
    /// 当前入站拖放阶段（悬停 / 投放 / 离开）。
    pub phase: InboundDragPhase,
    /// 相对窗口客户区的逻辑坐标（DPI 缩放后）；无法获取或离开阶段为 `None`。
    pub pos: Option<(f32, f32)>,
    /// 悬停或投放时的实时键盘修饰键状态。
    pub modifiers: Modifiers,
    /// 拖拽源声明的允许效果掩码（Windows `dwOKEffects` / Wayland `source_actions`）。
    pub allowed_effects: DropEffectMask,
    /// 拖拽源声明的首选默认效果（Windows `CFSTR_PREFERREDDROPEFFECT`）。
    pub preferred_effect: Option<DropEffect>,
    /// 是否为右键拖拽（在 `DragEnter` / `DragOver` 捕获 `MK_RBUTTON` 并保留至 `Drop`）。
    pub is_right_drag: bool,
    /// 平台层同期与宿主协商出的最终生效效果。
    pub negotiated_effect: DropEffect,
    /// 统一多形态拖拽载荷（`files` / `virtual_files` / `image` / `text` / `url`）。
    pub payload: PlatformDragPayload,
    /// 若本次 `Drop` 涉及虚拟文件流，提供异步/有界流式落盘句柄。
    pub virtual_file_drop: Option<crate::virtual_file::VirtualFileDropHandle>,
    /// 若非异步虚拟文件源超出 `64 MiB` 上限或路径不安全被显式拒收，携带结构化原因。
    pub virtual_files_rejected_reason: Option<String>,
}

impl InboundDragEvent {
    /// 构造离开取消事件（`InboundDragPhase::Leave`）。
    #[must_use]
    pub fn leave() -> Self {
        Self {
            phase: InboundDragPhase::Leave,
            ..Self::default()
        }
    }

    /// 兼容辅助：是否为投放事件（`phase == InboundDragPhase::Drop`）。
    #[must_use]
    pub const fn is_drop(&self) -> bool {
        matches!(self.phase, InboundDragPhase::Drop)
    }

    /// 构造基于已有 [`InboundDragEvent`] 协议字段的 [`ExternalDragContext`]。
    #[must_use]
    pub fn to_external_drag_context(&self) -> ExternalDragContext {
        ExternalDragContext {
            allowed_effects: self.allowed_effects,
            preferred_effect: self.preferred_effect,
            modifiers: self.modifiers,
            is_right_drag: self.is_right_drag,
            is_virtual_files: self.payload.files.is_empty()
                && !self.payload.virtual_files.is_empty(),
            is_from_temp_dir: is_any_path_in_temp_dir(&self.payload.files),
        }
    }
}

/// O(1) 零 I/O 同步外部拖放效果协商回调签名。
///
/// 在 Win32 `IDropTarget::{DragEnter, DragOver, Drop}` 内同步调用，必须基于纯内存命中缓存与
/// 卷/属性缓存即时返回生效 [`DropEffect`]，严禁执行任何同步磁盘或网络 I/O。
pub type InboundDropNegotiator = Arc<
    dyn Fn(Option<(f32, f32)>, &ExternalDragContext, &PlatformDragPayload) -> DropEffect
        + Send
        + Sync,
>;

fn inbound_drop_negotiators() -> &'static Mutex<HashMap<isize, InboundDropNegotiator>> {
    static REGISTRY: OnceLock<Mutex<HashMap<isize, InboundDropNegotiator>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 为指定原生窗口句柄注册或移除 O(1) 零 I/O 同步外部拖放效果协商回调。
pub fn register_inbound_drop_negotiator(hwnd: isize, negotiator: Option<InboundDropNegotiator>) {
    if let Ok(mut map) = inbound_drop_negotiators().lock() {
        match negotiator {
            Some(cb) => {
                map.insert(hwnd, cb);
            }
            None => {
                map.remove(&hwnd);
            }
        }
    }
}

/// 查询指定原生窗口句柄已注册的同步外部拖放效果协商回调。
#[must_use]
pub fn lookup_inbound_drop_negotiator(hwnd: isize) -> Option<InboundDropNegotiator> {
    inbound_drop_negotiators()
        .lock()
        .ok()
        .and_then(|map| map.get(&hwnd).cloned())
}

/// 清理指定窗口句柄的同步效果协商回调（窗口销毁时调用）。
pub fn clear_inbound_drop_negotiator(hwnd: isize) {
    register_inbound_drop_negotiator(hwnd, None);
}

/// 单次拖拽悬停采样的逻辑坐标与修饰键快照，用于 `DragOver` 节流去重。
pub type DragHoverSnapshot = (Option<(f32, f32)>, crate::window::Modifiers);

/// 判断连续 `DragOver` 采样与上次派发相比是否坐标与修饰键均未实质变化，用于节流去重避免高频刷屏。
#[must_use]
pub fn should_dedup_drag_hover(
    last: Option<DragHoverSnapshot>,
    pos: Option<(f32, f32)>,
    modifiers: crate::window::Modifiers,
) -> bool {
    match last {
        Some((last_pos, last_mods)) if last_mods == modifiers => match (last_pos, pos) {
            (Some((lx, ly)), Some((x, y))) => (lx - x).abs() < 0.25 && (ly - y).abs() < 0.25,
            (None, None) => true,
            _ => false,
        },
        _ => false,
    }
}

/// 窗口级跨程序拖入事件回调接口（供 Win32 OLE `IDropTarget` 同步协商与回传单一权威事件）。
#[cfg(windows)]
pub(crate) trait InboundDropSink: 'static {
    /// O(1) 零 I/O 同步协商当前悬停或投放位置的生效 [`DropEffect`]，用于精确回写 `*pdwEffect`。
    fn negotiate(
        &self,
        pos: Option<(f32, f32)>,
        ctx: &ExternalDragContext,
        payload: &PlatformDragPayload,
    ) -> DropEffect;
    /// 外部载荷悬停进入或移动时回调（单一权威 [`InboundDragEvent`]）。
    fn on_hover(&self, event: InboundDragEvent);
    /// 外部载荷离开窗口时回调。
    fn on_leave(&self);
    /// 外部载荷释放投递时回调（单一权威 [`InboundDragEvent`]）。
    fn on_drop(&self, event: InboundDragEvent);
}

/// 构造原生 Win32 OLE `IDropTarget` COM 对象（供窗口桥接与 Windows STA COM 集成测试直接驱动）。
#[cfg(windows)]
pub fn create_inbound_ole_drop_target<F>(
    hwnd: isize,
    negotiator: Option<InboundDropNegotiator>,
    on_event: F,
) -> ::windows::Win32::System::Ole::IDropTarget
where
    F: Fn(InboundDragEvent) + 'static,
{
    win32::create_inbound_ole_drop_target(hwnd, negotiator, on_event)
}

/// 窗口已安装的跨程序拖入桥接句柄。
#[cfg(windows)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct InboundDropRegistration {
    pub strategy: InboundDropStrategy,
    pub ole_registered: bool,
}

#[cfg(windows)]
pub(crate) fn install_inbound_drop_bridge<S: InboundDropSink>(
    hwnd: isize,
    elevation: ProcessElevationLevel,
    sink: S,
) -> InboundDropRegistration {
    win32::install_inbound_drop_bridge(hwnd, elevation, sink)
}

#[cfg(windows)]
pub(crate) fn revoke_inbound_drop_bridge(hwnd: isize, registration: InboundDropRegistration) {
    win32::revoke_inbound_drop_bridge(hwnd, registration);
}

#[cfg(windows)]
mod win32 {
    use core::ffi::c_void;
    use core::mem::ManuallyDrop;
    use std::cell::{Cell, RefCell};

    use ::windows::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE, HWND, POINT, POINTL};
    use ::windows::Win32::Graphics::Gdi::ScreenToClient;
    use ::windows::Win32::System::Com::{
        DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
    };
    use ::windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use ::windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
    use ::windows::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
    };
    use ::windows::Win32::System::Ole::{
        DROPEFFECT, IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium,
        RevokeDragDrop,
    };
    use ::windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetKeyState, VK_LBUTTON, VK_LWIN, VK_RWIN,
    };
    use ::windows::Win32::UI::Shell::DragAcceptFiles;
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CURSORINFO, ChangeWindowMessageFilterEx, GetCursorInfo, GetCursorPos, IDC_NO, LoadCursorW,
        MSGFLT_ALLOW, WM_COPYDATA, WM_DROPFILES,
    };
    use ::windows::core::{BOOL, PCWSTR, Ref, implement, s, w};

    use super::{
        CF_DIB_FORMAT, CF_DIBV5_FORMAT, CF_HDROP_FORMAT, CF_UNICODETEXT_FORMAT,
        CFSTR_LOGICALPERFORMEDDROPEFFECT_FORMAT_NAME, CFSTR_PERFORMEDDROPEFFECT_FORMAT_NAME,
        CFSTR_PREFERREDDROPEFFECT_FORMAT_NAME, DropEffect, DropEffectMask, ExternalDragContext,
        ExternalDragFeedback, ExternalDropPolicy, InboundDragEvent, InboundDragPhase,
        InboundDropNegotiator, InboundDropRegistration, InboundDropSink, InboundDropStrategy,
        MK_RBUTTON_BIT, PNG_CLIPBOARD_FORMAT_NAME, PlatformDragPayload,
        PlatformVirtualFileDescriptor, ProcessElevationLevel, ProcessIntegrityLevel,
        TargetDropCapabilities, UNIFORM_RESOURCE_LOCATOR_W_FORMAT_NAME, WM_COPYGLOBALDATA,
        classify_external_drag_feedback, clear_inbound_drop_negotiator, decode_cf_unicodetext,
        extract_platform_image_from_bytes, extract_url_with_text_fallback, is_any_path_in_temp_dir,
        modifiers_from_ole_key_state, negotiate_drop_effect, physical_client_to_logical,
        select_inbound_drop_strategy, should_dedup_drag_hover,
    };
    use crate::ole_drag::parse_cf_hdrop_payload;
    use crate::ole_drag::{
        DROPEFFECT_COPY_MASK, DROPEFFECT_LINK_MASK, DROPEFFECT_MOVE_MASK, DROPEFFECT_NONE_MASK,
    };
    use crate::overlay_host::FileDragEffect;
    use crate::z_order::{ZOrderHitTarget, ZOrderProbeFilter, probe_topmost_window_at_point};

    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_ELEVATION_CLASS: u32 = 20;
    const TOKEN_INTEGRITY_LEVEL_CLASS: u32 = 25;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    type GetCurrentProcessFn = unsafe extern "system" fn() -> HANDLE;
    type OpenProcessFn = unsafe extern "system" fn(u32, BOOL, u32) -> HANDLE;
    type QueryFullProcessImageNameWFn =
        unsafe extern "system" fn(HANDLE, u32, *mut u16, *mut u32) -> BOOL;
    type OpenProcessTokenFn = unsafe extern "system" fn(HANDLE, u32, *mut HANDLE) -> BOOL;
    type GetTokenInformationFn =
        unsafe extern "system" fn(HANDLE, u32, *mut c_void, u32, *mut u32) -> BOOL;
    type GetSidSubAuthorityCountFn = unsafe extern "system" fn(*const c_void) -> *const u8;
    type GetSidSubAuthorityFn = unsafe extern "system" fn(*const c_void, u32) -> *const u32;

    #[repr(C)]
    struct TokenElevation {
        token_is_elevated: u32,
    }

    #[repr(C)]
    struct SidAndAttributes {
        sid: *mut c_void,
        attributes: u32,
    }

    #[repr(C)]
    struct TokenMandatoryLabel {
        label: SidAndAttributes,
    }

    fn resolve_proc<T>(dll: PCWSTR, symbol: ::windows::core::PCSTR) -> Option<T> {
        // SAFETY: 通过 `GetModuleHandleW` / `LoadLibraryW` 与 `GetProcAddress` 动态解析系统 DLL 导出，
        // 避免强制引入额外的 `windows` crate feature。
        unsafe {
            let module = GetModuleHandleW(dll).or_else(|_| LoadLibraryW(dll)).ok()?;
            let proc = GetProcAddress(module, symbol)?;
            Some(core::mem::transmute_copy(&proc))
        }
    }

    fn query_token_elevation(process: HANDLE) -> ProcessElevationLevel {
        let Some(open_token) =
            resolve_proc::<OpenProcessTokenFn>(w!("advapi32.dll"), s!("OpenProcessToken"))
        else {
            return ProcessElevationLevel::Unknown;
        };
        let Some(get_info) =
            resolve_proc::<GetTokenInformationFn>(w!("advapi32.dll"), s!("GetTokenInformation"))
        else {
            return ProcessElevationLevel::Unknown;
        };

        let mut token = HANDLE::default();
        // SAFETY: `process` 为有效进程句柄，`token` 为有效输出指针。
        if !unsafe { open_token(process, TOKEN_QUERY, &mut token) }.as_bool() {
            return ProcessElevationLevel::Unknown;
        }
        let mut elev = TokenElevation {
            token_is_elevated: 0,
        };
        let mut returned: u32 = 0;
        let ok = unsafe {
            get_info(
                token,
                TOKEN_ELEVATION_CLASS,
                (&raw mut elev).cast::<c_void>(),
                core::mem::size_of::<TokenElevation>() as u32,
                &mut returned,
            )
        }
        .as_bool();
        unsafe {
            let _ = CloseHandle(token);
        }
        if !ok {
            return ProcessElevationLevel::Unknown;
        }
        if elev.token_is_elevated != 0 {
            ProcessElevationLevel::Elevated
        } else {
            ProcessElevationLevel::Standard
        }
    }

    fn query_token_integrity(process: HANDLE) -> ProcessIntegrityLevel {
        let Some(open_token) =
            resolve_proc::<OpenProcessTokenFn>(w!("advapi32.dll"), s!("OpenProcessToken"))
        else {
            return ProcessIntegrityLevel::Unknown;
        };
        let Some(get_info) =
            resolve_proc::<GetTokenInformationFn>(w!("advapi32.dll"), s!("GetTokenInformation"))
        else {
            return ProcessIntegrityLevel::Unknown;
        };
        let Some(get_count) = resolve_proc::<GetSidSubAuthorityCountFn>(
            w!("advapi32.dll"),
            s!("GetSidSubAuthorityCount"),
        ) else {
            return ProcessIntegrityLevel::Unknown;
        };
        let Some(get_sub) =
            resolve_proc::<GetSidSubAuthorityFn>(w!("advapi32.dll"), s!("GetSidSubAuthority"))
        else {
            return ProcessIntegrityLevel::Unknown;
        };

        let mut token = HANDLE::default();
        if !unsafe { open_token(process, TOKEN_QUERY, &mut token) }.as_bool() {
            return ProcessIntegrityLevel::Unknown;
        }
        let mut needed: u32 = 0;
        unsafe {
            let _ = get_info(
                token,
                TOKEN_INTEGRITY_LEVEL_CLASS,
                core::ptr::null_mut(),
                0,
                &mut needed,
            );
        }
        if needed < core::mem::size_of::<TokenMandatoryLabel>() as u32 || needed > 4096 {
            unsafe {
                let _ = CloseHandle(token);
            }
            return ProcessIntegrityLevel::Unknown;
        }
        let mut buf = vec![0u8; needed as usize];
        let ok = unsafe {
            get_info(
                token,
                TOKEN_INTEGRITY_LEVEL_CLASS,
                buf.as_mut_ptr().cast::<c_void>(),
                needed,
                &mut needed,
            )
        }
        .as_bool();
        let level = if ok {
            // SAFETY: `buf` 长度不少于 `TokenMandatoryLabel`，且由系统写入有效 SID 指针。
            unsafe {
                let label = &*(buf.as_ptr().cast::<TokenMandatoryLabel>());
                if label.label.sid.is_null() {
                    ProcessIntegrityLevel::Unknown
                } else {
                    let count_ptr = get_count(label.label.sid);
                    if count_ptr.is_null() || *count_ptr == 0 {
                        ProcessIntegrityLevel::Unknown
                    } else {
                        let last_idx = u32::from(*count_ptr - 1);
                        let rid_ptr = get_sub(label.label.sid, last_idx);
                        if rid_ptr.is_null() {
                            ProcessIntegrityLevel::Unknown
                        } else {
                            ProcessIntegrityLevel::from_win32_rid(*rid_ptr)
                        }
                    }
                }
            }
        } else {
            ProcessIntegrityLevel::Unknown
        };
        unsafe {
            let _ = CloseHandle(token);
        }
        level
    }

    pub(super) fn current_process_elevation() -> ProcessElevationLevel {
        let Some(get_current) =
            resolve_proc::<GetCurrentProcessFn>(w!("kernel32.dll"), s!("GetCurrentProcess"))
        else {
            return ProcessElevationLevel::Unknown;
        };
        let handle = unsafe { get_current() };
        query_token_elevation(handle)
    }

    pub(super) fn current_process_integrity() -> ProcessIntegrityLevel {
        let Some(get_current) =
            resolve_proc::<GetCurrentProcessFn>(w!("kernel32.dll"), s!("GetCurrentProcess"))
        else {
            return ProcessIntegrityLevel::Unknown;
        };
        let handle = unsafe { get_current() };
        query_token_integrity(handle)
    }

    fn query_external_process_info(
        pid: u32,
        source_integrity: ProcessIntegrityLevel,
    ) -> (ProcessIntegrityLevel, Option<String>) {
        if pid == 0 {
            return (ProcessIntegrityLevel::Unknown, None);
        }
        let Some(open_process) =
            resolve_proc::<OpenProcessFn>(w!("kernel32.dll"), s!("OpenProcess"))
        else {
            return (ProcessIntegrityLevel::Unknown, None);
        };
        let handle = unsafe { open_process(PROCESS_QUERY_LIMITED_INFORMATION, BOOL(0), pid) };
        if handle.is_invalid() || handle.0.is_null() {
            // 若标准用户（Medium IL）因权限不足无法打开目标进程，通常表明目标为高完整性/管理员进程。
            let inferred = if source_integrity == ProcessIntegrityLevel::Medium {
                ProcessIntegrityLevel::High
            } else {
                ProcessIntegrityLevel::Unknown
            };
            return (inferred, None);
        }

        let mut integrity = query_token_integrity(handle);
        if integrity == ProcessIntegrityLevel::Unknown
            && source_integrity == ProcessIntegrityLevel::Medium
        {
            // 若能打开进程句柄但无法查询其令牌，同样按 UIPI 高权限目标保守标记。
            integrity = ProcessIntegrityLevel::High;
        }

        let name = if let Some(query_name) = resolve_proc::<QueryFullProcessImageNameWFn>(
            w!("kernel32.dll"),
            s!("QueryFullProcessImageNameW"),
        ) {
            let mut buf = vec![0u16; 512];
            let mut len = buf.len() as u32;
            if unsafe { query_name(handle, 0, buf.as_mut_ptr(), &mut len) }.as_bool() && len > 0 {
                let full = String::from_utf16_lossy(&buf[..len as usize]);
                std::path::Path::new(&full)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(str::to_string)
            } else {
                None
            }
        } else {
            None
        };

        unsafe {
            let _ = CloseHandle(handle);
        }
        (integrity, name)
    }

    fn is_system_cursor_no_drop() -> bool {
        let mut ci = CURSORINFO {
            cbSize: core::mem::size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `ci.cbSize` 已初始化，仅只读查询当前全局光标句柄。
        if unsafe { GetCursorInfo(&mut ci) }.is_err() {
            return false;
        }
        let Ok(no_cursor) = (unsafe { LoadCursorW(None, IDC_NO) }) else {
            return false;
        };
        ci.hCursor == no_cursor
    }

    pub(super) fn probe_external_drag_feedback(
        cursor_screen: (i32, i32),
        source_integrity: ProcessIntegrityLevel,
        negotiated_effect: FileDragEffect,
        filter: &ZOrderProbeFilter,
    ) -> ExternalDragFeedback {
        let cursor_is_no_drop = is_system_cursor_no_drop();
        match probe_topmost_window_at_point(cursor_screen.0, cursor_screen.1, filter) {
            ZOrderHitTarget::ExternalWindow {
                hwnd, process_id, ..
            } => {
                let (target_integrity, target_name) =
                    query_external_process_info(process_id, source_integrity);
                classify_external_drag_feedback(
                    source_integrity,
                    Some(hwnd),
                    Some(process_id),
                    target_name,
                    target_integrity,
                    cursor_is_no_drop,
                    negotiated_effect,
                )
            }
            ZOrderHitTarget::AppWindow { .. }
            | ZOrderHitTarget::DesktopBlank
            | ZOrderHitTarget::Unsupported => classify_external_drag_feedback(
                source_integrity,
                None,
                None,
                None,
                ProcessIntegrityLevel::Unknown,
                cursor_is_no_drop,
                negotiated_effect,
            ),
        }
    }

    pub(super) fn sample_elevated_drag_hover(
        filter: &ZOrderProbeFilter,
    ) -> (bool, Option<isize>, (i32, i32)) {
        // SAFETY: 仅只读查询全局左键位与鼠标屏幕坐标，绝不抢占焦点或访问剪贴板。
        let left_down = (unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } as u16 & 0x8000) != 0;
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_err() {
            return (left_down, None, (0, 0));
        }
        let hovered_app = if left_down {
            probe_topmost_window_at_point(pt.x, pt.y, filter).app_hwnd()
        } else {
            None
        };
        (left_down, hovered_app, (pt.x, pt.y))
    }

    fn read_hglobal_bytes(data_obj: &IDataObject, cf_format: u16) -> Option<Vec<u8>> {
        let fmt = FORMATETC {
            cfFormat: cf_format,
            ptd: core::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        // SAFETY: 按 COM `IDataObject::GetData` 契约读取后必须通过 `ReleaseStgMedium` 释放介质。
        let mut medium = unsafe { data_obj.GetData(&fmt) }.ok()?;
        let result = if medium.tymed == TYMED_HGLOBAL.0 as u32 {
            unsafe {
                let hglobal = medium.u.hGlobal;
                let size = GlobalSize(hglobal);
                if size == 0 {
                    None
                } else {
                    let ptr = GlobalLock(hglobal).cast::<u8>();
                    if ptr.is_null() {
                        None
                    } else {
                        let slice = core::slice::from_raw_parts(ptr, size);
                        let owned = slice.to_vec();
                        let _ = GlobalUnlock(hglobal);
                        Some(owned)
                    }
                }
            }
        } else {
            None
        };
        unsafe {
            ReleaseStgMedium(&mut medium);
        }
        result
    }

    fn register_clipboard_format(name: &str) -> u16 {
        let wide: Vec<u16> = name.encode_utf16().chain(core::iter::once(0)).collect();
        // SAFETY: `wide` 以 NUL 终止且在调用期间有效。
        unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) as u16 }
    }

    fn read_preferred_drop_effect(data_obj: &IDataObject) -> Option<DropEffect> {
        let cf = register_clipboard_format(CFSTR_PREFERREDDROPEFFECT_FORMAT_NAME);
        if cf == 0 {
            return None;
        }
        let bytes = read_hglobal_bytes(data_obj, cf)?;
        if bytes.len() < 4 {
            return None;
        }
        let mask = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        DropEffect::from_win32_mask(mask)
    }

    fn write_dword_format_to_data_object(data_obj: &IDataObject, format_name: &str, value: u32) {
        let cf = register_clipboard_format(format_name);
        if cf == 0 {
            return;
        }
        // SAFETY: 分配 4 字节可移动全局内存写入 DWORD，若 `SetData` 失败则释放介质避免泄漏。
        unsafe {
            let Ok(hglobal) = GlobalAlloc(GMEM_MOVEABLE, 4) else {
                return;
            };
            let ptr = GlobalLock(hglobal).cast::<u8>();
            if ptr.is_null() {
                let _ = GlobalFree(Some(hglobal));
                return;
            }
            core::ptr::copy_nonoverlapping(value.to_le_bytes().as_ptr(), ptr, 4);
            let _ = GlobalUnlock(hglobal);

            let fmt = FORMATETC {
                cfFormat: cf,
                ptd: core::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            };
            let mut medium = STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: hglobal },
                pUnkForRelease: ManuallyDrop::new(None),
            };
            if data_obj.SetData(&fmt, &medium, true).is_err() {
                ReleaseStgMedium(&mut medium);
            }
        }
    }

    /// 按 Microsoft Learn Shell 协议向源 `IDataObject` 回写执行结果，彻底防止优化移动双删。
    fn write_drop_effect_feedback_to_data_object(data_obj: &IDataObject, effect: DropEffect) {
        match effect {
            DropEffect::Move => {
                // 优化移动协议：目标直接移动磁盘文件，回写 Performed = NONE + LogicalPerformed = MOVE。
                write_dword_format_to_data_object(
                    data_obj,
                    CFSTR_PERFORMEDDROPEFFECT_FORMAT_NAME,
                    DROPEFFECT_NONE_MASK,
                );
                write_dword_format_to_data_object(
                    data_obj,
                    CFSTR_LOGICALPERFORMEDDROPEFFECT_FORMAT_NAME,
                    DROPEFFECT_MOVE_MASK,
                );
            }
            DropEffect::Copy => {
                write_dword_format_to_data_object(
                    data_obj,
                    CFSTR_PERFORMEDDROPEFFECT_FORMAT_NAME,
                    DROPEFFECT_COPY_MASK,
                );
                write_dword_format_to_data_object(
                    data_obj,
                    CFSTR_LOGICALPERFORMEDDROPEFFECT_FORMAT_NAME,
                    DROPEFFECT_COPY_MASK,
                );
            }
            DropEffect::Link => {
                write_dword_format_to_data_object(
                    data_obj,
                    CFSTR_PERFORMEDDROPEFFECT_FORMAT_NAME,
                    DROPEFFECT_LINK_MASK,
                );
                write_dword_format_to_data_object(
                    data_obj,
                    CFSTR_LOGICALPERFORMEDDROPEFFECT_FORMAT_NAME,
                    DROPEFFECT_LINK_MASK,
                );
            }
            DropEffect::None => {}
        }
    }

    fn extract_payload_from_data_object(data_obj: &IDataObject) -> PlatformDragPayload {
        let mut payload = PlatformDragPayload::default();

        if let Some(hdrop_bytes) = read_hglobal_bytes(data_obj, CF_HDROP_FORMAT)
            && let Ok(paths) = parse_cf_hdrop_payload(&hdrop_bytes)
        {
            payload.files = paths;
        }

        // 仅当无本地 CF_HDROP 路径时提取轻量虚拟文件描述符（零 CFSTR_FILECONTENTS 请求，绝不触发延迟渲染）。
        if payload.files.is_empty()
            && let Ok(descriptors) =
                crate::virtual_file::extract_descriptors_from_data_object(data_obj)
        {
            payload.virtual_files = descriptors
                .iter()
                .map(PlatformVirtualFileDescriptor::from)
                .collect();
        }

        let url_fmt = register_clipboard_format(UNIFORM_RESOURCE_LOCATOR_W_FORMAT_NAME);
        let url_bytes = if url_fmt != 0 {
            read_hglobal_bytes(data_obj, url_fmt)
        } else {
            None
        };
        let text_bytes = read_hglobal_bytes(data_obj, CF_UNICODETEXT_FORMAT);

        if let Some(ref raw_text) = text_bytes
            && let Ok(text) = decode_cf_unicodetext(raw_text)
            && !text.is_empty()
        {
            payload.text = Some(text);
        }
        payload.url = extract_url_with_text_fallback(url_bytes.as_deref(), text_bytes.as_deref());

        // 提取入站图像载荷（按 PNG -> CF_DIBV5 -> CF_DIB 优先级）。
        let png_fmt = register_clipboard_format(PNG_CLIPBOARD_FORMAT_NAME);
        let png_bytes = if png_fmt != 0 {
            read_hglobal_bytes(data_obj, png_fmt)
        } else {
            None
        };
        let dibv5_bytes = if png_bytes.is_none() {
            read_hglobal_bytes(data_obj, CF_DIBV5_FORMAT)
        } else {
            None
        };
        let dib_bytes = if png_bytes.is_none() && dibv5_bytes.is_none() {
            read_hglobal_bytes(data_obj, CF_DIB_FORMAT)
        } else {
            None
        };
        payload.image = extract_platform_image_from_bytes(
            png_bytes.as_deref(),
            dibv5_bytes.as_deref(),
            dib_bytes.as_deref(),
        );

        payload
    }

    fn ole_point_to_logical(hwnd: HWND, pt: &POINTL) -> Option<(f32, f32)> {
        if hwnd.0.is_null() {
            return Some((pt.x as f32, pt.y as f32));
        }
        let mut client_pt = POINT { x: pt.x, y: pt.y };
        // SAFETY: `hwnd` 为已注册 `IDropTarget` 的有效窗口句柄，`client_pt` 指向有效栈内存。
        if unsafe { ScreenToClient(hwnd, &mut client_pt) }.as_bool() {
            let scale = crate::win32_window::win32::scale_factor(hwnd.0 as isize);
            Some(physical_client_to_logical(client_pt.x, client_pt.y, scale))
        } else {
            None
        }
    }

    fn ole_modifiers(grfkeystate: MODIFIERKEYS_FLAGS) -> crate::window::Modifiers {
        // SAFETY: `GetKeyState` 为只读虚拟键状态查询。
        let meta_pressed = unsafe {
            (GetKeyState(i32::from(VK_LWIN.0)) < 0) || (GetKeyState(i32::from(VK_RWIN.0)) < 0)
        };
        modifiers_from_ole_key_state(grfkeystate.0, meta_pressed)
    }

    #[implement(IDropTarget)]
    struct NativeOleDropTarget {
        hwnd: HWND,
        sink: Box<dyn InboundDropSink>,
        hovering_payload: RefCell<Option<PlatformDragPayload>>,
        hovering_preferred_effect: Cell<Option<DropEffect>>,
        hovering_is_right_drag: Cell<bool>,
        hovering_is_virtual_files: Cell<bool>,
        hovering_is_from_temp_dir: Cell<bool>,
        last_hover_state: RefCell<Option<super::DragHoverSnapshot>>,
    }

    impl NativeOleDropTarget {
        fn new(hwnd: HWND, sink: Box<dyn InboundDropSink>) -> Self {
            Self {
                hwnd,
                sink,
                hovering_payload: RefCell::new(None),
                hovering_preferred_effect: Cell::new(None),
                hovering_is_right_drag: Cell::new(false),
                hovering_is_virtual_files: Cell::new(false),
                hovering_is_from_temp_dir: Cell::new(false),
                last_hover_state: RefCell::new(None),
            }
        }

        fn clear_hover_state(&self) {
            *self.hovering_payload.borrow_mut() = None;
            self.hovering_preferred_effect.set(None);
            self.hovering_is_right_drag.set(false);
            self.hovering_is_virtual_files.set(false);
            self.hovering_is_from_temp_dir.set(false);
            *self.last_hover_state.borrow_mut() = None;
        }
    }

    impl IDropTarget_Impl for NativeOleDropTarget_Impl {
        fn DragEnter(
            &self,
            pdataobj: Ref<'_, IDataObject>,
            grfkeystate: MODIFIERKEYS_FLAGS,
            pt: &POINTL,
            pdweffect: *mut DROPEFFECT,
        ) -> windows_core::Result<()> {
            let raw_allowed = if !pdweffect.is_null() {
                // SAFETY: 按 COM `IDropTarget::DragEnter` 契约读取入口 `dwOKEffects`。
                unsafe { (*pdweffect).0 }
            } else {
                0
            };
            let allowed_effects = DropEffectMask::from_win32_mask(raw_allowed);
            let preferred_effect = pdataobj.as_ref().and_then(read_preferred_drop_effect);
            let payload = pdataobj
                .as_ref()
                .map(extract_payload_from_data_object)
                .unwrap_or_default();
            let has_payload = !payload.is_empty();
            let is_right_drag = (grfkeystate.0 & MK_RBUTTON_BIT) != 0;
            let is_virtual_files = payload.files.is_empty() && !payload.virtual_files.is_empty();
            let is_from_temp_dir = is_any_path_in_temp_dir(&payload.files);

            let negotiated = if has_payload {
                let pos = ole_point_to_logical(self.hwnd, pt);
                let modifiers = ole_modifiers(grfkeystate);
                let ctx = ExternalDragContext {
                    allowed_effects,
                    preferred_effect,
                    modifiers,
                    is_right_drag,
                    is_virtual_files,
                    is_from_temp_dir,
                };
                let effect = self.sink.negotiate(pos, &ctx, &payload);
                *self.hovering_payload.borrow_mut() = Some(payload.clone());
                self.hovering_preferred_effect.set(preferred_effect);
                self.hovering_is_right_drag.set(is_right_drag);
                self.hovering_is_virtual_files.set(is_virtual_files);
                self.hovering_is_from_temp_dir.set(is_from_temp_dir);
                *self.last_hover_state.borrow_mut() = Some((pos, modifiers));
                self.sink.on_hover(InboundDragEvent {
                    phase: InboundDragPhase::Hover,
                    pos,
                    modifiers,
                    allowed_effects: if is_virtual_files {
                        allowed_effects & DropEffectMask::COPY
                    } else {
                        allowed_effects
                    },
                    preferred_effect,
                    is_right_drag,
                    negotiated_effect: effect,
                    payload,
                    virtual_file_drop: None,
                    virtual_files_rejected_reason: None,
                });
                effect
            } else {
                self.clear_hover_state();
                DropEffect::None
            };

            if !pdweffect.is_null() {
                // SAFETY: 按 COM `IDropTarget::DragEnter` 契约写回精确协商的 `*pdwEffect`。
                unsafe {
                    *pdweffect = DROPEFFECT(negotiated.to_win32_mask());
                }
            }
            Ok(())
        }

        fn DragOver(
            &self,
            grfkeystate: MODIFIERKEYS_FLAGS,
            pt: &POINTL,
            pdweffect: *mut DROPEFFECT,
        ) -> windows_core::Result<()> {
            let raw_allowed = if !pdweffect.is_null() {
                // SAFETY: 按 COM `IDropTarget::DragOver` 契约读取入口 `dwOKEffects`。
                unsafe { (*pdweffect).0 }
            } else {
                0
            };
            let allowed_effects = DropEffectMask::from_win32_mask(raw_allowed);
            if (grfkeystate.0 & MK_RBUTTON_BIT) != 0 {
                self.hovering_is_right_drag.set(true);
            }
            let payload_opt = self.hovering_payload.borrow().clone();
            let negotiated = if let Some(payload) = payload_opt {
                let pos = ole_point_to_logical(self.hwnd, pt);
                let modifiers = ole_modifiers(grfkeystate);
                let preferred_effect = self.hovering_preferred_effect.get();
                let is_right_drag = self.hovering_is_right_drag.get();
                let is_virtual_files = self.hovering_is_virtual_files.get();
                let is_from_temp_dir = self.hovering_is_from_temp_dir.get();
                let ctx = ExternalDragContext {
                    allowed_effects,
                    preferred_effect,
                    modifiers,
                    is_right_drag,
                    is_virtual_files,
                    is_from_temp_dir,
                };
                // 每次 DragOver 均同步协商并写回 *pdwEffect，确保 OS 光标与目标命中实时同步。
                let effect = self.sink.negotiate(pos, &ctx, &payload);
                let last = *self.last_hover_state.borrow();
                if !should_dedup_drag_hover(last, pos, modifiers) {
                    *self.last_hover_state.borrow_mut() = Some((pos, modifiers));
                    self.sink.on_hover(InboundDragEvent {
                        phase: InboundDragPhase::Hover,
                        pos,
                        modifiers,
                        allowed_effects: if is_virtual_files {
                            allowed_effects & DropEffectMask::COPY
                        } else {
                            allowed_effects
                        },
                        preferred_effect,
                        is_right_drag,
                        negotiated_effect: effect,
                        payload,
                        virtual_file_drop: None,
                        virtual_files_rejected_reason: None,
                    });
                }
                effect
            } else {
                DropEffect::None
            };

            if !pdweffect.is_null() {
                // SAFETY: 按 COM `IDropTarget::DragOver` 契约写回精确协商的 `*pdwEffect`。
                unsafe {
                    *pdweffect = DROPEFFECT(negotiated.to_win32_mask());
                }
            }
            Ok(())
        }

        fn DragLeave(&self) -> windows_core::Result<()> {
            let had_payload = self.hovering_payload.borrow().is_some();
            self.clear_hover_state();
            if had_payload {
                self.sink.on_leave();
            }
            Ok(())
        }

        fn Drop(
            &self,
            pdataobj: Ref<'_, IDataObject>,
            grfkeystate: MODIFIERKEYS_FLAGS,
            pt: &POINTL,
            pdweffect: *mut DROPEFFECT,
        ) -> windows_core::Result<()> {
            let raw_allowed = if !pdweffect.is_null() {
                // SAFETY: 按 COM `IDropTarget::Drop` 契约读取入口 `dwOKEffects`。
                unsafe { (*pdweffect).0 }
            } else {
                0
            };
            let allowed_effects = DropEffectMask::from_win32_mask(raw_allowed);
            let cached_payload = self.hovering_payload.borrow().clone();
            let cached_preferred = self.hovering_preferred_effect.get();
            // `Drop` 时 `grfKeyState` 中的鼠标按键位已清零，必须继承 `DragEnter`/`DragOver` 捕获的 `MK_RBUTTON`。
            let is_right_drag =
                self.hovering_is_right_drag.get() || ((grfkeystate.0 & MK_RBUTTON_BIT) != 0);
            self.clear_hover_state();

            let preferred_effect = pdataobj
                .as_ref()
                .and_then(read_preferred_drop_effect)
                .or(cached_preferred);
            let payload = pdataobj
                .as_ref()
                .map(extract_payload_from_data_object)
                .filter(|p| !p.is_empty())
                .or(cached_payload)
                .unwrap_or_default();
            let has_payload = !payload.is_empty();
            let is_virtual_files = payload.files.is_empty() && !payload.virtual_files.is_empty();
            let is_from_temp_dir = is_any_path_in_temp_dir(&payload.files);

            let final_effect = if has_payload {
                let pos = ole_point_to_logical(self.hwnd, pt);
                let modifiers = ole_modifiers(grfkeystate);
                let ctx = ExternalDragContext {
                    allowed_effects,
                    preferred_effect,
                    modifiers,
                    is_right_drag,
                    is_virtual_files,
                    is_from_temp_dir,
                };
                let mut effect = self.sink.negotiate(pos, &ctx, &payload);
                let mut virtual_file_drop = None;
                let mut virtual_files_rejected_reason = None;

                if is_virtual_files && effect != DropEffect::None {
                    if let Some(data_obj) = pdataobj.as_ref() {
                        match crate::virtual_file::begin_virtual_file_drop_from_data_object(
                            data_obj,
                            crate::virtual_file::DEFAULT_SYNC_COPY_MAX_BYTES,
                        ) {
                            Ok(handle) => {
                                virtual_file_drop = Some(handle);
                            }
                            Err(err) => {
                                // 非异步源超限（> 64 MiB）或安全校验失败时显式拒收，绝不阻塞 UI。
                                effect = DropEffect::None;
                                virtual_files_rejected_reason = Some(err.to_string());
                            }
                        }
                    } else {
                        effect = DropEffect::None;
                        virtual_files_rejected_reason =
                            Some("virtual file drop missing IDataObject".to_string());
                    }
                }

                // 非右键菜单延迟决断时，立即向源 IDataObject 回写 Performed / LogicalPerformed 协议防双删。
                if !is_right_drag && let Some(data_obj) = pdataobj.as_ref() {
                    write_drop_effect_feedback_to_data_object(data_obj, effect);
                }

                self.sink.on_drop(InboundDragEvent {
                    phase: InboundDragPhase::Drop,
                    pos,
                    modifiers,
                    allowed_effects: if is_virtual_files {
                        allowed_effects & DropEffectMask::COPY
                    } else {
                        allowed_effects
                    },
                    preferred_effect,
                    is_right_drag,
                    negotiated_effect: effect,
                    payload,
                    virtual_file_drop,
                    virtual_files_rejected_reason,
                });
                effect
            } else {
                DropEffect::None
            };

            if !pdweffect.is_null() {
                // SAFETY: 按 COM `IDropTarget::Drop` 契约写回最终执行效果 `*pdwEffect`。
                unsafe {
                    *pdweffect = DROPEFFECT(final_effect.to_win32_mask());
                }
            }
            Ok(())
        }
    }

    struct CallbackDropSink<F> {
        negotiator: Option<InboundDropNegotiator>,
        on_event: F,
    }

    impl<F> InboundDropSink for CallbackDropSink<F>
    where
        F: Fn(InboundDragEvent) + 'static,
    {
        fn negotiate(
            &self,
            pos: Option<(f32, f32)>,
            ctx: &ExternalDragContext,
            payload: &PlatformDragPayload,
        ) -> DropEffect {
            if let Some(neg) = &self.negotiator {
                neg(pos, ctx, payload)
            } else {
                negotiate_drop_effect(
                    ctx,
                    TargetDropCapabilities::default(),
                    ExternalDropPolicy::default(),
                )
            }
        }

        fn on_hover(&self, event: InboundDragEvent) {
            (self.on_event)(event);
        }

        fn on_leave(&self) {
            (self.on_event)(InboundDragEvent::leave());
        }

        fn on_drop(&self, event: InboundDragEvent) {
            (self.on_event)(event);
        }
    }

    pub(super) fn create_inbound_ole_drop_target<F>(
        hwnd_raw: isize,
        negotiator: Option<InboundDropNegotiator>,
        on_event: F,
    ) -> IDropTarget
    where
        F: Fn(InboundDragEvent) + 'static,
    {
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let sink = CallbackDropSink {
            negotiator,
            on_event,
        };
        NativeOleDropTarget::new(hwnd, Box::new(sink)).into()
    }

    pub(super) fn install_inbound_drop_bridge<S: InboundDropSink>(
        hwnd_raw: isize,
        elevation: ProcessElevationLevel,
        sink: S,
    ) -> InboundDropRegistration {
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let strategy = select_inbound_drop_strategy(elevation);
        match strategy {
            InboundDropStrategy::ElevatedWmDropFilesFallback => {
                // 管理员进程：放行 WM_DROPFILES / WM_COPYDATA / 0x0049 并显式撤销 OLE IDropTarget 触发降级。
                // SAFETY: `hwnd` 为当前线程刚创建的有效窗口句柄。
                unsafe {
                    let _ = ChangeWindowMessageFilterEx(hwnd, WM_DROPFILES, MSGFLT_ALLOW, None);
                    let _ = ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, None);
                    let _ =
                        ChangeWindowMessageFilterEx(hwnd, WM_COPYGLOBALDATA, MSGFLT_ALLOW, None);
                    let _ = RevokeDragDrop(hwnd);
                    DragAcceptFiles(hwnd, true);
                }
                InboundDropRegistration {
                    strategy,
                    ole_registered: false,
                }
            }
            InboundDropStrategy::NativeOleDropTarget => {
                let target: IDropTarget = NativeOleDropTarget::new(hwnd, Box::new(sink)).into();
                // SAFETY: 当前线程已处于 OLE STA 套间，`hwnd` 为有效窗口句柄。
                let ole_ok = unsafe { RegisterDragDrop(hwnd, &target) }.is_ok();
                if !ole_ok {
                    // 若 OLE 注册失败，自动安全回退到 WM_DROPFILES 通道。
                    unsafe {
                        DragAcceptFiles(hwnd, true);
                    }
                }
                InboundDropRegistration {
                    strategy,
                    ole_registered: ole_ok,
                }
            }
        }
    }

    pub(super) fn revoke_inbound_drop_bridge(
        hwnd_raw: isize,
        registration: InboundDropRegistration,
    ) {
        if hwnd_raw != 0 {
            clear_inbound_drop_negotiator(hwnd_raw);
        }
        if hwnd_raw == 0 || !registration.ole_registered {
            return;
        }
        let hwnd = HWND(hwnd_raw as *mut c_void);
        // SAFETY: 仅在曾成功 `RegisterDragDrop` 的窗口销毁前配对撤销。
        unsafe {
            let _ = RevokeDragDrop(hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::ScreenRect;

    #[test]
    fn unicodetext_roundtrip_preserves_ascii_and_unicode() {
        // 使用 Unicode 转义保持代码字符串字面量符合英文守卫。
        let sample = "Hello \u{4E2D}\u{6587} 123";
        let encoded = encode_cf_unicodetext(sample).expect("encode valid text");
        assert_eq!(encoded.len() % 2, 0);
        assert_eq!(&encoded[encoded.len() - 2..], &[0, 0]);
        assert_eq!(
            decode_cf_unicodetext(&encoded).expect("decode valid text"),
            sample
        );

        // 内嵌 NUL 必须拒绝编码
        assert!(encode_cf_unicodetext("bad\0text").is_err());
        // 奇数长度字节必须拒绝解码
        assert!(decode_cf_unicodetext(&[0x41, 0x00, 0x42]).is_err());
    }

    #[test]
    fn url_w_and_text_fallback_encode_decode_properly() {
        let url = "https://example.com/assets/sample?id=42";
        let raw = encode_uniform_resource_locator_w(url).expect("encode url");
        assert_eq!(
            decode_uniform_resource_locator_w(&raw).expect("decode url"),
            url
        );

        // 非法 URL 拒绝编码
        assert!(encode_uniform_resource_locator_w("not a url").is_err());
        assert!(encode_uniform_resource_locator_w("plain_filename.png").is_err());

        // 当 UniformResourceLocatorW 缺失时，回退至 CF_UNICODETEXT 识别合法 URL
        let text_url = encode_cf_unicodetext("file:///C:/Users/demo/test.png").expect("encode");
        assert_eq!(
            extract_url_with_text_fallback(None, Some(&text_url)),
            Some("file:///C:/Users/demo/test.png".to_string())
        );

        // 普通非 URL 文本不误判为 URL
        let plain_text = encode_cf_unicodetext("just normal prose").expect("encode");
        assert_eq!(
            extract_url_with_text_fallback(None, Some(&plain_text)),
            None
        );
    }

    #[test]
    fn in_process_fast_path_routes_same_window_cross_window_and_external() {
        let mut session = InProcessFileDragSession::new();
        let payload = PlatformDragPayload::from_files(vec![PathBuf::from("C:\\tmp\\a.png")]);
        assert!(session.begin(100, payload.clone(), 1, (10, 10)));
        assert_eq!(
            session.current_route(),
            Some(InProcessDragRoute::SameWindow { window_hwnd: 100 })
        );
        assert!(!session.should_handoff_to_external_ole());

        // 跨窗口移动至本进程另一扇未被遮挡窗口（hwnd=200）：直通不降级
        let route_cross = session.update_pointer(
            (500, 200),
            Modifiers::default(),
            &ZOrderHitTarget::AppWindow {
                hwnd: 200,
                rect: ScreenRect::new(400, 0, 800, 600),
            },
        );
        assert_eq!(
            route_cross,
            Some(InProcessDragRoute::CrossWindow {
                source_hwnd: 100,
                target_hwnd: 200,
            })
        );
        assert!(!session.should_handoff_to_external_ole());

        // 移至第三方遮挡窗上方：切入 External 路由；若 HoldGate 武装则暂缓移交 OLE
        session.set_hold_gate_armed(true);
        let route_ext = session.update_pointer(
            (900, 300),
            Modifiers::default(),
            &ZOrderHitTarget::ExternalWindow {
                hwnd: 999,
                process_id: 7777,
                rect: ScreenRect::new(800, 0, 500, 500),
            },
        );
        assert_eq!(
            route_ext,
            Some(InProcessDragRoute::External {
                target_hwnd: Some(999),
                target_process_id: Some(7777),
            })
        );
        assert!(!session.should_handoff_to_external_ole());

        session.set_hold_gate_armed(false);
        assert!(session.should_handoff_to_external_ole());

        // 拖回本应用目标窗后直接松手完成进程内直通投递
        let _ = session.update_pointer(
            (450, 120),
            Modifiers {
                control: true,
                ..Modifiers::default()
            },
            &ZOrderHitTarget::AppWindow {
                hwnd: 200,
                rect: ScreenRect::new(400, 0, 800, 600),
            },
        );
        let drop_res = session.finish_drop().expect("in-process drop result");
        assert_eq!(drop_res.source_hwnd, 100);
        assert_eq!(drop_res.target_hwnd, 200);
        assert!(drop_res.modifiers.control);
        assert_eq!(drop_res.payload, payload);
        assert!(!session.is_active());
    }

    #[test]
    fn uipi_and_inbound_drop_strategy_decisions_are_accurate() {
        assert_eq!(
            select_inbound_drop_strategy(ProcessElevationLevel::Standard),
            InboundDropStrategy::NativeOleDropTarget
        );
        assert_eq!(
            select_inbound_drop_strategy(ProcessElevationLevel::Unknown),
            InboundDropStrategy::NativeOleDropTarget
        );
        assert_eq!(
            select_inbound_drop_strategy(ProcessElevationLevel::Elevated),
            InboundDropStrategy::ElevatedWmDropFilesFallback
        );

        // 非管理员（Medium）向管理员（High）外拖且光标为 IDC_NO -> UIPI 禁止态
        let uipi_blocked = classify_external_drag_feedback(
            ProcessIntegrityLevel::Medium,
            Some(555),
            Some(8888),
            Some("admin_tool.exe".to_string()),
            ProcessIntegrityLevel::High,
            true,
            FileDragEffect::None,
        );
        assert_eq!(
            uipi_blocked.reject_reason,
            Some(ExternalDropRejectReason::UipiElevationBlocked)
        );
        assert_eq!(
            uipi_blocked.target_process_name.as_deref(),
            Some("admin_tool.exe")
        );

        // 同权限（Medium -> Medium）拒绝 -> 普通目标拒绝
        let normal_reject = classify_external_drag_feedback(
            ProcessIntegrityLevel::Medium,
            Some(556),
            Some(8889),
            Some("notepad.exe".to_string()),
            ProcessIntegrityLevel::Medium,
            true,
            FileDragEffect::None,
        );
        assert_eq!(
            normal_reject.reject_reason,
            Some(ExternalDropRejectReason::TargetRejected)
        );

        // 管理员（High）向普通程序（Medium）投递成功 -> 无拒绝原因
        let high_to_medium_ok = classify_external_drag_feedback(
            ProcessIntegrityLevel::High,
            Some(557),
            Some(8890),
            Some("explorer.exe".to_string()),
            ProcessIntegrityLevel::Medium,
            false,
            FileDragEffect::Copy,
        );
        assert_eq!(high_to_medium_ok.reject_reason, None);
    }

    #[test]
    fn elevated_hover_poller_enforces_dual_gate_and_30ms_throttle() {
        let mut poller = ElevatedDropHoverPoller::new();
        let t0 = Instant::now();

        // Gate 1 blocks polling while mouse_down_inside is true.
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0,
                gate: ElevatedHoverPollGate {
                    mouse_down_inside: true,
                    internal_drag_active: false,
                },
                left_button_down: true,
                cursor_over_app_window: Some(10),
                cursor_screen: (100, 100),
            }),
            ElevatedHoverTransition::None
        );

        // Gate 2 blocks polling while an internal drag is active.
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(40),
                gate: ElevatedHoverPollGate {
                    mouse_down_inside: false,
                    internal_drag_active: true,
                },
                left_button_down: true,
                cursor_over_app_window: Some(10),
                cursor_screen: (100, 100),
            }),
            ElevatedHoverTransition::None
        );

        // Gate opens while left button is still held: must not false-trigger before release.
        let open_gate = ElevatedHoverPollGate {
            mouse_down_inside: false,
            internal_drag_active: false,
        };
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(80),
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: Some(10),
                cursor_screen: (120, 140),
            }),
            ElevatedHoverTransition::None
        );

        // Release left button to enter Idle, then press outside all app windows to arm.
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(90),
                gate: open_gate,
                left_button_down: false,
                cursor_over_app_window: None,
                cursor_screen: (10, 10),
            }),
            ElevatedHoverTransition::None
        );
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(120),
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: None,
                cursor_screen: (10, 10),
            }),
            ElevatedHoverTransition::None
        );

        // Moving into an app window after arming outside enters hover.
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(160),
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: Some(10),
                cursor_screen: (120, 140),
            }),
            ElevatedHoverTransition::HoverEntered {
                target_hwnd: 10,
                cursor_screen: (120, 140),
            }
        );

        // 15ms later is still inside the 30ms throttle interval.
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(175),
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: Some(10),
                cursor_screen: (150, 160),
            }),
            ElevatedHoverTransition::None
        );

        // After 30ms with updated cursor coordinates -> HoverMoved.
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(195),
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: Some(10),
                cursor_screen: (150, 160),
            }),
            ElevatedHoverTransition::HoverMoved {
                target_hwnd: 10,
                cursor_screen: (150, 160),
            }
        );

        // Closing the gate immediately emits HoverLeft without waiting 30ms.
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(200),
                gate: ElevatedHoverPollGate {
                    mouse_down_inside: false,
                    internal_drag_active: true,
                },
                left_button_down: true,
                cursor_over_app_window: Some(10),
                cursor_screen: (150, 160),
            }),
            ElevatedHoverTransition::HoverLeft { previous_hwnd: 10 }
        );
        assert_eq!(poller.active_hover_hwnd(), None);
    }

    #[test]
    fn elevated_hover_poller_requires_release_and_outside_press_edge() {
        let mut poller = ElevatedDropHoverPoller::new();
        let t0 = Instant::now();
        let open_gate = ElevatedHoverPollGate {
            mouse_down_inside: false,
            internal_drag_active: false,
        };

        // Cold start with left button already pressed over an app window must not trigger.
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0,
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: Some(10),
                cursor_screen: (100, 100),
            }),
            ElevatedHoverTransition::None
        );

        // Release left button, then press inside an app window: must not trigger.
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(35),
                gate: open_gate,
                left_button_down: false,
                cursor_over_app_window: Some(10),
                cursor_screen: (100, 100),
            }),
            ElevatedHoverTransition::None
        );
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(70),
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: Some(10),
                cursor_screen: (100, 100),
            }),
            ElevatedHoverTransition::None
        );
        // Dragging outside and back inside while still holding an inside press must not trigger.
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(105),
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: None,
                cursor_screen: (10, 10),
            }),
            ElevatedHoverTransition::None
        );
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(140),
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: Some(10),
                cursor_screen: (110, 110),
            }),
            ElevatedHoverTransition::None
        );

        // Release, press outside, drag inside -> HoverEntered -> HoverMoved -> HoverLeft.
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(150),
                gate: open_gate,
                left_button_down: false,
                cursor_over_app_window: None,
                cursor_screen: (10, 10),
            }),
            ElevatedHoverTransition::None
        );
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(185),
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: None,
                cursor_screen: (10, 10),
            }),
            ElevatedHoverTransition::None
        );
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(220),
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: Some(10),
                cursor_screen: (120, 130),
            }),
            ElevatedHoverTransition::HoverEntered {
                target_hwnd: 10,
                cursor_screen: (120, 130),
            }
        );
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(255),
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: Some(10),
                cursor_screen: (160, 170),
            }),
            ElevatedHoverTransition::HoverMoved {
                target_hwnd: 10,
                cursor_screen: (160, 170),
            }
        );
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(290),
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: None,
                cursor_screen: (10, 10),
            }),
            ElevatedHoverTransition::HoverLeft { previous_hwnd: 10 }
        );

        // Gate closes while holding left button; reopening gate must require release first.
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(325),
                gate: ElevatedHoverPollGate {
                    mouse_down_inside: true,
                    internal_drag_active: false,
                },
                left_button_down: true,
                cursor_over_app_window: None,
                cursor_screen: (10, 10),
            }),
            ElevatedHoverTransition::None
        );
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(360),
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: None,
                cursor_screen: (10, 10),
            }),
            ElevatedHoverTransition::None
        );
        assert_eq!(
            poller.step(ElevatedHoverSample {
                now: t0 + Duration::from_millis(395),
                gate: open_gate,
                left_button_down: true,
                cursor_over_app_window: Some(10),
                cursor_screen: (130, 140),
            }),
            ElevatedHoverTransition::None
        );
    }

    #[test]
    fn high_dpi_ole_and_wm_dropfiles_coords_convert_to_logical() {
        // 覆盖 1.25 / 1.5 / 2.0 高 DPI 下 WM_DROPFILES 客户区物理像素换算
        let (x125, y125) = physical_client_to_logical(250, 500, 1.25);
        assert!((x125 - 200.0).abs() < 1e-4);
        assert!((y125 - 400.0).abs() < 1e-4);

        let (x150, y150) = physical_client_to_logical(300, 450, 1.5);
        assert!((x150 - 200.0).abs() < 1e-4);
        assert!((y150 - 300.0).abs() < 1e-4);

        let (x200, y200) = physical_client_to_logical(640, 360, 2.0);
        assert!((x200 - 320.0).abs() < 1e-4);
        assert!((y200 - 180.0).abs() < 1e-4);

        // 覆盖 OLE POINTL / 管理员轮询屏幕物理坐标相对窗口原点的逻辑坐标换算
        let (sx125, sy125) = screen_physical_to_client_logical(450, 700, 200, 200, 1.25);
        assert!((sx125 - 200.0).abs() < 1e-4);
        assert!((sy125 - 400.0).abs() < 1e-4);

        let (sx150, sy150) = screen_physical_to_client_logical(450, 600, 150, 150, 1.5);
        assert!((sx150 - 200.0).abs() < 1e-4);
        assert!((sy150 - 300.0).abs() < 1e-4);

        let (sx200, sy200) = screen_physical_to_client_logical(1040, 560, 400, 200, 2.0);
        assert!((sx200 - 320.0).abs() < 1e-4);
        assert!((sy200 - 180.0).abs() < 1e-4);

        // 非法缩放比回退 1.0
        assert_eq!(physical_client_to_logical(100, 200, 0.0), (100.0, 200.0));
        assert_eq!(
            physical_client_to_logical(100, 200, f64::NAN),
            (100.0, 200.0)
        );
    }

    #[test]
    fn ole_key_state_and_drag_hover_dedup_work_accurately() {
        let mods = modifiers_from_ole_key_state(0x0004 | 0x0008 | 0x0020, true);
        assert!(mods.shift);
        assert!(mods.control);
        assert!(mods.alt);
        assert!(mods.meta);

        let plain = modifiers_from_ole_key_state(0, false);
        assert_eq!(plain, crate::window::Modifiers::default());

        let last = Some((Some((100.0_f32, 200.0_f32)), plain));
        assert!(should_dedup_drag_hover(last, Some((100.1, 200.1)), plain));
        assert!(!should_dedup_drag_hover(last, Some((101.0, 200.0)), plain));
        assert!(!should_dedup_drag_hover(last, Some((100.0, 200.0)), mods));
    }

    #[test]
    fn inter_window_gap_does_not_trigger_external_ole_until_third_party_window_confirmed() {
        let mut session = InProcessFileDragSession::new();
        let payload = PlatformDragPayload::from_files(vec![PathBuf::from("C:\\tmp\\item.png")]);
        assert!(session.begin(100, payload, 1, (50, 50)));

        // Moving into an inter-window gap (`ZOrderHitTarget::DesktopBlank`) must NOT trigger OLE DoDragDrop.
        let gap_route = session.update_pointer(
            (850, 120),
            Modifiers::default(),
            &ZOrderHitTarget::DesktopBlank,
        );
        assert_eq!(
            gap_route,
            Some(InProcessDragRoute::External {
                target_hwnd: None,
                target_process_id: None,
            })
        );
        assert!(!session.should_handoff_to_external_ole());

        // Crossing into second in-process window keeps fast path active without OLE.
        let win2_route = session.update_pointer(
            (1020, 140),
            Modifiers::default(),
            &ZOrderHitTarget::AppWindow {
                hwnd: 200,
                rect: ScreenRect::new(960, 0, 800, 600),
            },
        );
        assert_eq!(
            win2_route,
            Some(InProcessDragRoute::CrossWindow {
                source_hwnd: 100,
                target_hwnd: 200,
            })
        );
        assert!(!session.should_handoff_to_external_ole());

        // Only landing on a confirmed non-process third-party window triggers delayed OLE.
        let ext_route = session.update_pointer(
            (2200, 300),
            Modifiers::default(),
            &ZOrderHitTarget::ExternalWindow {
                hwnd: 9001,
                process_id: 4242,
                rect: ScreenRect::new(1920, 0, 900, 700),
            },
        );
        assert_eq!(
            ext_route,
            Some(InProcessDragRoute::External {
                target_hwnd: Some(9001),
                target_process_id: Some(4242),
            })
        );
        assert!(session.should_handoff_to_external_ole());
    }

    #[test]
    fn unified_virtual_desktop_mixed_dpi_hit_and_client_conversion() {
        // Primary monitor at 100% DPI (1.0) and secondary monitor at 150% DPI (1.5) starting at x=1920.
        let windows = [
            (1u64, ScreenRect::new(100, 100, 800, 600), 1.0_f64),
            (2u64, ScreenRect::new(2020, 150, 1200, 900), 1.5_f64),
        ];

        // Inter-window gap at physical (1500, 300) hits neither window.
        assert_eq!(
            virtual_desktop_hit_to_client_logical(&windows, 1500, 300),
            None
        );

        // Hit on Window 2 on 150% DPI monitor converts using Window 2's own scale (1.5).
        let (hit_id, (lx, ly)) = virtual_desktop_hit_to_client_logical(&windows, 2320, 450)
            .expect("must hit secondary mixed-DPI window");
        assert_eq!(hit_id, 2);
        assert!((lx - 200.0).abs() < 0.01);
        assert!((ly - 200.0).abs() < 0.01);
    }

    #[test]
    fn ole_effect_negotiation_defaults_to_move_without_modifiers() {
        let all = DROPEFFECT_COPY_MASK | DROPEFFECT_MOVE_MASK | DROPEFFECT_LINK_MASK;
        let copy_and_move = DROPEFFECT_COPY_MASK | DROPEFFECT_MOVE_MASK;

        // 无修饰键且同时允许移动与复制时，尊重默认移动意图，不再强制降级为复制。
        assert_eq!(
            negotiate_ole_effect_mask(all, 0, true),
            DROPEFFECT_MOVE_MASK
        );
        assert_eq!(
            negotiate_ole_effect_mask(copy_and_move, 0, true),
            DROPEFFECT_MOVE_MASK
        );

        // 允许集合不含移动时按 COPY -> LINK -> NONE 回退。
        assert_eq!(
            negotiate_ole_effect_mask(DROPEFFECT_COPY_MASK | DROPEFFECT_LINK_MASK, 0, true),
            DROPEFFECT_COPY_MASK
        );
        assert_eq!(
            negotiate_ole_effect_mask(DROPEFFECT_LINK_MASK, 0, true),
            DROPEFFECT_LINK_MASK
        );
        assert_eq!(
            negotiate_ole_effect_mask(DROPEFFECT_NONE_MASK, 0, true),
            DROPEFFECT_NONE_MASK
        );

        // 载荷为空时无论允许掩码或修饰键为何均返回 NONE。
        assert_eq!(
            negotiate_ole_effect_mask(all, 0, false),
            DROPEFFECT_NONE_MASK
        );
        assert_eq!(
            negotiate_ole_effect_mask(all, 0x0008, false),
            DROPEFFECT_NONE_MASK
        );
        assert_eq!(
            negotiate_ole_effect_mask(all, 0x0020, false),
            DROPEFFECT_NONE_MASK
        );
    }

    #[test]
    fn ole_effect_negotiation_honors_standard_desktop_modifiers() {
        const MK_SHIFT_BIT: u32 = 0x0004;
        const MK_CONTROL_BIT: u32 = 0x0008;
        const MK_ALT_BIT: u32 = 0x0020;

        let all = DROPEFFECT_COPY_MASK | DROPEFFECT_MOVE_MASK | DROPEFFECT_LINK_MASK;
        let copy_and_move = DROPEFFECT_COPY_MASK | DROPEFFECT_MOVE_MASK;

        // Ctrl -> 复制
        assert_eq!(
            negotiate_ole_effect_mask(all, MK_CONTROL_BIT, true),
            DROPEFFECT_COPY_MASK
        );
        assert_eq!(
            negotiate_ole_effect_mask(copy_and_move, MK_CONTROL_BIT, true),
            DROPEFFECT_COPY_MASK
        );

        // Shift -> 移动
        assert_eq!(
            negotiate_ole_effect_mask(all, MK_SHIFT_BIT, true),
            DROPEFFECT_MOVE_MASK
        );
        assert_eq!(
            negotiate_ole_effect_mask(copy_and_move, MK_SHIFT_BIT, true),
            DROPEFFECT_MOVE_MASK
        );

        // Alt 或 Ctrl+Shift -> 链接
        assert_eq!(
            negotiate_ole_effect_mask(all, MK_ALT_BIT, true),
            DROPEFFECT_LINK_MASK
        );
        assert_eq!(
            negotiate_ole_effect_mask(all, MK_CONTROL_BIT | MK_SHIFT_BIT, true),
            DROPEFFECT_LINK_MASK
        );
        assert_eq!(
            negotiate_ole_effect_mask(all, MK_CONTROL_BIT | MK_ALT_BIT, true),
            DROPEFFECT_LINK_MASK
        );
    }

    #[test]
    fn ole_effect_negotiation_falls_back_to_single_allowed_effect_without_invalid_bits() {
        const MK_SHIFT_BIT: u32 = 0x0004;
        const MK_CONTROL_BIT: u32 = 0x0008;
        const MK_ALT_BIT: u32 = 0x0020;
        const DROPEFFECT_SCROLL_BIT: u32 = 0x8000_0000;
        const INVALID_BITS: u32 = DROPEFFECT_SCROLL_BIT | 0x0000_FF00;

        let key_states = [
            0,
            MK_CONTROL_BIT,
            MK_SHIFT_BIT,
            MK_ALT_BIT,
            MK_CONTROL_BIT | MK_SHIFT_BIT,
        ];

        // 仅允许单一效果时，所有修饰键均严格回退到允许集合内的唯一合法效果，且不携带非法位。
        for single in [
            DROPEFFECT_COPY_MASK,
            DROPEFFECT_MOVE_MASK,
            DROPEFFECT_LINK_MASK,
        ] {
            for &keys in &key_states {
                assert_eq!(negotiate_ole_effect_mask(single, keys, true), single);
                let with_noise = single | INVALID_BITS;
                let negotiated = negotiate_ole_effect_mask(with_noise, keys, true);
                assert_eq!(negotiated, single);
                assert_eq!(negotiated & !with_noise, 0);
            }
        }

        // 仅包含非标准高位掩码时必须返回 NONE，绝不泄漏非法位掩码。
        for &keys in &key_states {
            assert_eq!(
                negotiate_ole_effect_mask(INVALID_BITS, keys, true),
                DROPEFFECT_NONE_MASK
            );
        }

        // 请求链接但允许集合不含链接时，回退至默认允许顺序（MOVE -> COPY）。
        let copy_and_move = DROPEFFECT_COPY_MASK | DROPEFFECT_MOVE_MASK;
        assert_eq!(
            negotiate_ole_effect_mask(copy_and_move, MK_ALT_BIT, true),
            DROPEFFECT_MOVE_MASK
        );
        assert_eq!(
            negotiate_ole_effect_mask(copy_and_move, MK_CONTROL_BIT | MK_SHIFT_BIT, true),
            DROPEFFECT_MOVE_MASK
        );
    }

    #[test]
    fn negotiate_drop_effect_enforces_intersection_and_virtual_file_copy_lock() {
        let mut ctx = ExternalDragContext {
            allowed_effects: DropEffectMask::ALL,
            ..Default::default()
        };
        assert_eq!(
            negotiate_drop_effect(
                &ctx,
                TargetDropCapabilities::none(),
                ExternalDropPolicy::FollowSystem,
            ),
            DropEffect::None
        );

        // 虚拟文件强制收敛为仅 COPY，即便源声明 ALL 且同卷亦不可 Move 或 Link。
        ctx.is_virtual_files = true;
        let writable_same = TargetDropCapabilities::writable_folder(true);
        assert_eq!(
            effective_allowed_drop_effects(&ctx, writable_same),
            DropEffectMask::COPY
        );
        assert_eq!(
            negotiate_drop_effect(&ctx, writable_same, ExternalDropPolicy::FollowSystem),
            DropEffect::Copy
        );
        ctx.modifiers.shift = true;
        assert_eq!(
            negotiate_drop_effect(&ctx, writable_same, ExternalDropPolicy::FollowSystem),
            DropEffect::None
        );
    }

    #[test]
    fn negotiate_drop_effect_copy_link_source_never_moves_and_rejects_shift() {
        // 典型仅允许 COPY|LINK 源：同卷默认 COPY，按 Shift 严格返回 None。
        let mut ctx = ExternalDragContext {
            allowed_effects: DropEffectMask::COPY | DropEffectMask::LINK,
            ..Default::default()
        };
        let same_vol = TargetDropCapabilities::writable_folder(true);
        assert_eq!(
            negotiate_drop_effect(&ctx, same_vol, ExternalDropPolicy::FollowSystem),
            DropEffect::Copy
        );

        ctx.modifiers.shift = true;
        assert_eq!(
            negotiate_drop_effect(&ctx, same_vol, ExternalDropPolicy::FollowSystem),
            DropEffect::None
        );

        ctx.modifiers.shift = false;
        ctx.modifiers.alt = true;
        assert_eq!(
            negotiate_drop_effect(&ctx, same_vol, ExternalDropPolicy::FollowSystem),
            DropEffect::Link
        );
    }

    #[test]
    fn negotiate_drop_effect_respects_preferred_temp_guardrail_and_policies() {
        let same_vol = TargetDropCapabilities::writable_folder(true);
        let cross_vol = TargetDropCapabilities::writable_folder(false);

        // 1. 源 preferred_effect 优先于默认同卷/策略，但受限于 effective_allowed。
        let pref_ctx = ExternalDragContext {
            allowed_effects: DropEffectMask::ALL,
            preferred_effect: Some(DropEffect::Copy),
            ..Default::default()
        };
        assert_eq!(
            negotiate_drop_effect(&pref_ctx, same_vol, ExternalDropPolicy::FollowSystem),
            DropEffect::Copy
        );

        let disallowed_pref = ExternalDragContext {
            allowed_effects: DropEffectMask::COPY,
            preferred_effect: Some(DropEffect::Move),
            ..Default::default()
        };
        assert_eq!(
            negotiate_drop_effect(&disallowed_pref, same_vol, ExternalDropPolicy::FollowSystem),
            DropEffect::Copy
        );

        // 2. %TEMP% 通用安全护栏：同卷无修饰键降级 COPY。
        let temp_ctx = ExternalDragContext {
            allowed_effects: DropEffectMask::ALL,
            is_from_temp_dir: true,
            ..Default::default()
        };
        assert_eq!(
            negotiate_drop_effect(&temp_ctx, same_vol, ExternalDropPolicy::FollowSystem),
            DropEffect::Copy
        );

        // 3. FollowSystem vs AlwaysCopy 策略切换。
        let normal_ctx = ExternalDragContext {
            allowed_effects: DropEffectMask::ALL,
            ..Default::default()
        };
        assert_eq!(
            negotiate_drop_effect(&normal_ctx, same_vol, ExternalDropPolicy::FollowSystem),
            DropEffect::Move
        );
        assert_eq!(
            negotiate_drop_effect(&normal_ctx, cross_vol, ExternalDropPolicy::FollowSystem),
            DropEffect::Copy
        );
        assert_eq!(
            negotiate_drop_effect(&normal_ctx, same_vol, ExternalDropPolicy::AlwaysCopy),
            DropEffect::Copy
        );

        // 4. AlwaysCopy 下按住 Shift 仍允许显式 Move。
        let mut shift_ctx = normal_ctx;
        shift_ctx.modifiers.shift = true;
        assert_eq!(
            negotiate_drop_effect(&shift_ctx, same_vol, ExternalDropPolicy::AlwaysCopy),
            DropEffect::Move
        );
    }

    #[test]
    fn negotiate_drop_effect_right_drag_never_returns_none_when_allowed_non_empty() {
        let ctx = ExternalDragContext {
            allowed_effects: DropEffectMask::COPY | DropEffectMask::LINK,
            is_right_drag: true,
            modifiers: crate::window::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let target = TargetDropCapabilities::writable_folder(true);
        let eff = negotiate_drop_effect(&ctx, target, ExternalDropPolicy::FollowSystem);
        assert_ne!(eff, DropEffect::None);
        assert_eq!(
            effective_allowed_drop_effects(&ctx, target),
            DropEffectMask::COPY | DropEffectMask::LINK
        );
    }

    #[test]
    fn lexical_temp_dir_matching_enforces_path_boundaries() {
        let base = Path::new("/tmp/sandbox-temp");
        assert!(is_path_under_dir_lexical(
            Path::new("/tmp/sandbox-temp/a.txt"),
            base
        ));
        assert!(is_path_under_dir_lexical(
            Path::new("/tmp/sandbox-temp/sub/b.png"),
            base
        ));
        assert!(!is_path_under_dir_lexical(
            Path::new("/tmp/sandbox-temp-other/a.txt"),
            base
        ));
    }

    #[test]
    fn extract_platform_image_prefers_png_and_falls_back_to_dib() {
        let rgba = vec![255, 0, 0, 128, 0, 255, 0, 255];
        let png = crate::clipboard::encode_rgba_to_png(2, 1, &rgba).expect("encode png");
        let dib = crate::clipboard::encode_rgba_to_bottom_up_dib(2, 1, &rgba).expect("encode dib");

        let from_png =
            extract_platform_image_from_bytes(Some(&png), Some(&dib), None).expect("extract png");
        assert_eq!(from_png.width, 2);
        assert_eq!(from_png.height, 1);
        assert_eq!(from_png.mime, "image/png");
        assert_eq!(from_png.bytes, png);

        let from_dibv5 = extract_platform_image_from_bytes(None, Some(&dib), None)
            .expect("extract dibv5 fallback");
        assert_eq!(from_dibv5.width, 2);
        assert_eq!(from_dibv5.height, 1);
        assert_eq!(from_dibv5.mime, "image/png");
        let (w, h, decoded) =
            crate::clipboard::decode_png_to_rgba(&from_dibv5.bytes).expect("decode fallback png");
        assert_eq!((w, h), (2, 1));
        assert_eq!(decoded, rgba);
    }

    #[test]
    fn inbound_drop_negotiator_registry_roundtrip() {
        let hwnd = 0x55AA_1730isize;
        assert!(lookup_inbound_drop_negotiator(hwnd).is_none());
        let neg: InboundDropNegotiator = std::sync::Arc::new(|_, _, _| DropEffect::Link);
        register_inbound_drop_negotiator(hwnd, Some(neg));
        let found = lookup_inbound_drop_negotiator(hwnd).expect("registered negotiator");
        assert_eq!(
            found(
                None,
                &ExternalDragContext::default(),
                &PlatformDragPayload::default()
            ),
            DropEffect::Link
        );
        clear_inbound_drop_negotiator(hwnd);
        assert!(lookup_inbound_drop_negotiator(hwnd).is_none());
    }

    #[test]
    fn looks_like_url_is_ascii_case_insensitive_and_cf_unicodetext_bounds_checked() {
        assert!(looks_like_url("HTTPS://Example.COM/path"));
        assert!(looks_like_url("  MailTo:user@example.com  "));
        assert!(!looks_like_url("https://bad host/path"));
        assert!(!looks_like_url("ftp:/missing-slash"));

        let sample = "Hello \u{4E16}\u{754C}";
        let encoded = encode_cf_unicodetext(sample).expect("encode utf16");
        assert_eq!(
            decode_cf_unicodetext(&encoded).expect("decode utf16"),
            sample
        );

        let oversized_text = "a".repeat(crate::clipboard::MAX_CLIPBOARD_BYTES + 1);
        assert!(encode_cf_unicodetext(&oversized_text).is_err());
    }

    #[test]
    fn guarded_in_process_session_blocks_ole_handoff_until_drag_guard_allows() {
        let mut session = InProcessFileDragSession::new();
        let payload = PlatformDragPayload::from_files(vec![PathBuf::from("C:\\tmp\\doc.txt")]);
        assert!(session.begin_guarded(100, payload, 1, (10, 10)));
        assert!(!session.is_outbound_guard_allowed());

        let _ = session.update_pointer(
            (900, 300),
            Modifiers::default(),
            &ZOrderHitTarget::ExternalWindow {
                hwnd: 999,
                process_id: 7777,
                rect: ScreenRect::new(800, 0, 500, 500),
            },
        );
        // 未通过 DragGuard 武装或跨窗门控前严禁交棒系统级 OLE。
        assert!(!session.should_handoff_to_external_ole());
        assert!(!session.should_handoff_to_external_ole_with_guard(false));

        // 通过 DragGuard 放行后才允许延迟交棒。
        session.set_outbound_guard_allowed(true);
        assert!(session.should_handoff_to_external_ole());
        assert!(session.should_handoff_to_external_ole_with_guard(true));
    }
}
