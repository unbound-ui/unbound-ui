//! Win32 OLE 向外拖拽通道、COM `Low Mandatory Label` 安全初始化与纯 UTF-16 `CF_HDROP` 编解码。
//!
//! 本模块拆分为两部分：
//!
//! * **平台无关策略与编码层**：[`OutboundFileDragRequest`]、[`OutboundDragRequest`]、
//!   [`OutboundFileDragOutcome`]、[`build_cf_hdrop_payload`]、[`parse_cf_hdrop_payload`]、
//!   [`evaluate_ole_continue_drag`] 及 `DROPEFFECT_*` 位掩码映射，可在任意平台完成无头单元测试；
//! * **Windows 原生 OLE 实现**：基于 `windows = "0.62.2"` 的 COM `IDataObject`、`IDropSource`
//!   与 `DoDragDrop`，在启动时初始化 COM `Low Mandatory Label`（`S:(ML;;NW;;;LW)`）解决
//!   High IL → Medium IL `RPC_E_ACCESS_DENIED`，仅写入纯 UTF-16 `CF_HDROP`（`fWide = 1`）
//!   及一期 `Text` / `Url` 格式，`Alt+Tab` 切换外部程序期间保持 OLE 会话存活，并每 `30ms`
//!   采样外部目标进程名、`GetCursorInfo(IDC_NO)` 与 UIPI 禁止态输出结构化 [`ExternalDragFeedback`]。

use std::path::PathBuf;

use crate::drag_bridge::{
    ExternalDragFeedback, PlatformDragPayload, encode_cf_unicodetext,
    encode_uniform_resource_locator_w,
};
use crate::overlay_host::FileDragEffect;
use crate::window::PlatformError;

/// Win32 `DROPEFFECT_NONE` 位掩码（`0`）。
pub const DROPEFFECT_NONE_MASK: u32 = 0;
/// Win32 `DROPEFFECT_COPY` 位掩码（`1`）。
pub const DROPEFFECT_COPY_MASK: u32 = 1;
/// Win32 `DROPEFFECT_MOVE` 位掩码（`2`）。
pub const DROPEFFECT_MOVE_MASK: u32 = 2;
/// Win32 `DROPEFFECT_LINK` 位掩码（`4`）。
pub const DROPEFFECT_LINK_MASK: u32 = 4;

/// Win32 鼠标与修饰键掩码常量（用于纯逻辑 `QueryContinueDrag` 测试）。
pub const MK_LBUTTON_MASK: u32 = 0x0001;
pub const MK_RBUTTON_MASK: u32 = 0x0002;
pub const MK_SHIFT_MASK: u32 = 0x0004;
pub const MK_CONTROL_MASK: u32 = 0x0008;
pub const MK_ALT_MASK: u32 = 0x0020;

/// `DROPFILES` 头部固定字节长度（`pFiles: u32` + `pt: POINT(i32, i32)` + `fNC: u32` + `fWide: u32`）。
pub const DROPFILES_HEADER_BYTES: usize = 20;

/// COM `Low Mandatory Label` 安全描述符 SDDL 字符串。
///
/// 在高完整性（管理员）进程启动早期通过 `CoInitializeSecurity` 写入 `S:(ML;;NW;;;LW)`，
/// 允许中完整性（标准用户）外部桌面应用在跨程序外拖时合法回调本进程的 `IDataObject`，
/// 避免触发 `RPC_E_ACCESS_DENIED`。
pub const COM_LOW_MANDATORY_LABEL_SDDL: &str = "S:(ML;;NW;;;LW)";

/// 进程级 COM `Low Mandatory Label` 安全初始化结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ComSecurityInitStatus {
    /// 成功应用 `S:(ML;;NW;;;LW)` 安全描述符。
    Initialized,
    /// 进程先前已初始化过 COM 安全设置（`RPC_E_TOO_LATE`），安全保持现状。
    AlreadyInitialized,
    /// 初始化调用返回失败或系统导出不可用（记录错误码供诊断）。
    Failed(i32),
    /// 非 Windows 平台无需初始化。
    Unsupported,
}

/// 幂等初始化进程级 COM `Low Mandatory Label` 安全描述符（`S:(ML;;NW;;;LW)`）。
///
/// 应在主 UI 线程调用 `OleInitialize` 之后、任何 COM/OLE 跨进程调用之前尽早执行；
/// 重复调用将直接返回首次初始化缓存结果。
#[must_use]
pub fn init_com_low_mandatory_security() -> ComSecurityInitStatus {
    #[cfg(windows)]
    {
        win32::init_com_low_mandatory_security()
    }
    #[cfg(not(windows))]
    {
        ComSecurityInitStatus::Unsupported
    }
}

/// `IDropSource::QueryContinueDrag` 的跨平台纯逻辑动作决策。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OleContinueAction {
    /// 保持 OLE 拖放循环继续存活（含 `Alt+Tab` 切窗期间按住左键的场景）。
    Continue,
    /// 左键已释放，提交当前拖放操作。
    Drop,
    /// 按下 `Esc` 或右键，立即取消本次拖放操作。
    Cancel,
}

/// 纯逻辑评估 `IDropSource::QueryContinueDrag` 动作。
///
/// 显式约定：`Alt`（`MK_ALT_MASK`）及 `Alt+Tab` 切往外部程序期间只要左键仍处于按下状态，
/// 绝不取消 OLE 会话，以支持用户切窗后向目标外部程序投递文件。
#[must_use]
pub const fn evaluate_ole_continue_drag(
    escape_pressed: bool,
    key_state_mask: u32,
) -> OleContinueAction {
    if escape_pressed || (key_state_mask & MK_RBUTTON_MASK) != 0 {
        return OleContinueAction::Cancel;
    }
    if (key_state_mask & MK_LBUTTON_MASK) == 0 {
        return OleContinueAction::Drop;
    }
    OleContinueAction::Continue
}

/// 向外部桌面应用发起文件拖出操作的请求参数（向后兼容接口）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboundFileDragRequest {
    /// 待向外拖出的文件路径列表。
    pub paths: Vec<PathBuf>,
    /// 是否允许目标应用执行复制（`DROPEFFECT_COPY`）。
    pub allow_copy: bool,
    /// 是否允许目标应用执行移动（`DROPEFFECT_MOVE`）。
    pub allow_move: bool,
    /// 是否允许目标应用创建快捷方式/链接（`DROPEFFECT_LINK`）。
    pub allow_link: bool,
}

impl OutboundFileDragRequest {
    /// 构造默认仅允许复制（`allow_copy = true`）的向外文件拖出请求。
    #[must_use]
    pub fn new(paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            allow_copy: true,
            allow_move: false,
            allow_link: false,
        }
    }

    /// 将允许的效果开关映射为 Win32 `DROPEFFECT_*` 位掩码。
    #[must_use]
    pub const fn allowed_effect_mask(&self) -> u32 {
        let mut mask = DROPEFFECT_NONE_MASK;
        if self.allow_copy {
            mask |= DROPEFFECT_COPY_MASK;
        }
        if self.allow_move {
            mask |= DROPEFFECT_MOVE_MASK;
        }
        if self.allow_link {
            mask |= DROPEFFECT_LINK_MASK;
        }
        mask
    }

    /// 校验请求合法性：路径列表不可为空、单条路径不可为空或含内嵌 NUL，且至少允许一种拖放效果。
    ///
    /// # Errors
    /// 当路径为空、包含非法 NUL 字符或未启用任何拖放效果时返回 [`PlatformError::Window`]。
    pub fn validate(&self) -> Result<(), PlatformError> {
        if self.paths.is_empty() {
            return Err(PlatformError::Window(
                "outbound file drag requires at least one path".to_string(),
            ));
        }
        if self.allowed_effect_mask() == DROPEFFECT_NONE_MASK {
            return Err(PlatformError::Window(
                "outbound file drag requires at least one allowed drop effect".to_string(),
            ));
        }
        for path in &self.paths {
            let (is_empty, has_nul) = inspect_path_utf16(path);
            if is_empty {
                return Err(PlatformError::Window(
                    "outbound file drag path must not be empty".to_string(),
                ));
            }
            if has_nul {
                return Err(PlatformError::Window(
                    "outbound file drag path must not contain interior NUL characters".to_string(),
                ));
            }
        }
        Ok(())
    }
}

/// 支持多形态标准载荷（`Files` / `Text` / `Url`）与 30ms 外部目标探测的外拖请求。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboundDragRequest {
    /// 多形态标准拖拽载荷。
    pub payload: PlatformDragPayload,
    /// 是否允许目标应用执行复制（`DROPEFFECT_COPY`）。
    pub allow_copy: bool,
    /// 是否允许目标应用执行移动（`DROPEFFECT_MOVE`）。
    pub allow_move: bool,
    /// 是否允许目标应用创建快捷方式/链接（`DROPEFFECT_LINK`）。
    pub allow_link: bool,
    /// 外部 Z 序探测时需跳过的本应用幽灵窗或源窗口句柄列表。
    pub excluded_hwnds: Vec<isize>,
}

impl OutboundDragRequest {
    /// 从多形态载荷构造默认允许复制的外拖请求。
    #[must_use]
    pub fn new(payload: PlatformDragPayload) -> Self {
        Self {
            payload,
            allow_copy: true,
            allow_move: false,
            allow_link: false,
            excluded_hwnds: Vec::new(),
        }
    }

    /// 将允许的效果开关映射为 Win32 `DROPEFFECT_*` 位掩码。
    #[must_use]
    pub const fn allowed_effect_mask(&self) -> u32 {
        let mut mask = DROPEFFECT_NONE_MASK;
        if self.allow_copy {
            mask |= DROPEFFECT_COPY_MASK;
        }
        if self.allow_move {
            mask |= DROPEFFECT_MOVE_MASK;
        }
        if self.allow_link {
            mask |= DROPEFFECT_LINK_MASK;
        }
        mask
    }

    /// 校验多形态外拖请求合法性。
    ///
    /// # Errors
    /// 当载荷为空、缺少可用效果或编码校验失败时返回 [`PlatformError::Window`]。
    pub fn validate(&self) -> Result<(), PlatformError> {
        if self.payload.is_empty() {
            return Err(PlatformError::Window(
                "outbound drag requires a non-empty payload".to_string(),
            ));
        }
        if self.allowed_effect_mask() == DROPEFFECT_NONE_MASK {
            return Err(PlatformError::Window(
                "outbound drag requires at least one allowed drop effect".to_string(),
            ));
        }
        if !self.payload.files.is_empty() {
            let _ = build_cf_hdrop_payload(&self.payload.files)?;
        }
        if let Some(ref text) = self.payload.text {
            if !text.is_empty() {
                let _ = encode_cf_unicodetext(text)?;
            }
        }
        if let Some(ref url) = self.payload.url {
            if !url.is_empty() {
                let _ = encode_uniform_resource_locator_w(url)?;
            }
        }
        Ok(())
    }
}

/// 向外文件拖出操作的最终结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OutboundFileDragOutcome {
    /// 目标应用接受了拖放，附带协商后的最终效果。
    Completed(FileDragEffect),
    /// 用户取消了拖放（如按下 `Esc`、右键取消或释放在不接受拖放的位置）。
    Cancelled,
    /// 当前平台不支持原生 OLE 向外文件拖出。
    Unsupported,
}

/// 将 Win32 `DROPEFFECT` 掩码解析为 [`FileDragEffect`]。
#[must_use]
pub const fn effect_from_win32_mask(mask: u32) -> FileDragEffect {
    if (mask & DROPEFFECT_MOVE_MASK) != 0 {
        FileDragEffect::Move
    } else if (mask & DROPEFFECT_COPY_MASK) != 0 {
        FileDragEffect::Copy
    } else if (mask & DROPEFFECT_LINK_MASK) != 0 {
        FileDragEffect::Link
    } else {
        FileDragEffect::None
    }
}

/// 零分配检查路径编码为 UTF-16 后是否为空或包含内嵌 NUL。
fn inspect_path_utf16(path: &std::path::Path) -> (bool, bool) {
    let mut is_empty = true;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        for unit in path.as_os_str().encode_wide() {
            is_empty = false;
            if unit == 0 {
                return (false, true);
            }
        }
    }
    #[cfg(not(windows))]
    {
        for unit in path.to_string_lossy().encode_utf16() {
            is_empty = false;
            if unit == 0 {
                return (false, true);
            }
        }
    }
    (is_empty, false)
}

/// 单次 `CF_HDROP` 解析允许的最大路径条目数。
const MAX_CF_HDROP_PATHS: usize = 65_536;

/// 将单个路径直接以 UTF-16LE 写入输出缓冲（不含末尾 NUL），同步校验非空、无内嵌 NUL 与字节上限。
fn append_path_utf16le(path: &std::path::Path, bytes: &mut Vec<u8>) -> Result<(), PlatformError> {
    let start_len = bytes.len();
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        for unit in path.as_os_str().encode_wide() {
            if unit == 0 {
                return Err(PlatformError::Window(
                    "CF_HDROP path must not contain interior NUL characters".to_string(),
                ));
            }
            if bytes.len().saturating_add(6) > crate::clipboard::MAX_CLIPBOARD_BYTES {
                return Err(PlatformError::Window(
                    "CF_HDROP payload exceeds maximum clipboard size".to_string(),
                ));
            }
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
    }
    #[cfg(not(windows))]
    {
        for unit in path.to_string_lossy().encode_utf16() {
            if unit == 0 {
                return Err(PlatformError::Window(
                    "CF_HDROP path must not contain interior NUL characters".to_string(),
                ));
            }
            if bytes.len().saturating_add(6) > crate::clipboard::MAX_CLIPBOARD_BYTES {
                return Err(PlatformError::Window(
                    "CF_HDROP payload exceeds maximum clipboard size".to_string(),
                ));
            }
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
    }
    if bytes.len() == start_len {
        return Err(PlatformError::Window(
            "CF_HDROP path must not be empty".to_string(),
        ));
    }
    Ok(())
}

/// 构造符合 Win32 `CF_HDROP` 规范的纯 UTF-16 二进制载荷（`fWide = 1`）。
///
/// 布局严格遵循 Windows Shell `DROPFILES` 结构：
/// - 偏移 `0..4`：`pFiles = 20`（`u32` 小端序）
/// - 偏移 `4..8`：`pt.x = 0`（`i32` 小端序）
/// - 偏移 `8..12`：`pt.y = 0`（`i32` 小端序）
/// - 偏移 `12..16`：`fNC = 0`（`u32` 小端序）
/// - 偏移 `16..20`：`fWide = 1`（`u32` 小端序，`TRUE` 表示纯 UTF-16LE，防第三方中文乱码）
/// - 偏移 `20..`：逐条路径的 UTF-16LE 字节流，路径间以单 `0x0000` 分隔，末尾额外追加一个 `0x0000` 构成双空终止。
///
/// # Errors
/// 当 `paths` 为空、包含空路径、含内嵌 NUL 字符或超出 [`crate::clipboard::MAX_CLIPBOARD_BYTES`] 上限时返回 [`PlatformError::Window`]。
pub fn build_cf_hdrop_payload(paths: &[PathBuf]) -> Result<Vec<u8>, PlatformError> {
    if paths.is_empty() {
        return Err(PlatformError::Window(
            "CF_HDROP payload requires at least one path".to_string(),
        ));
    }
    if paths.len() > MAX_CF_HDROP_PATHS {
        return Err(PlatformError::Window(
            "CF_HDROP payload exceeds maximum path count".to_string(),
        ));
    }

    let estimated = DROPFILES_HEADER_BYTES
        .saturating_add(paths.len().saturating_mul(64))
        .min(crate::clipboard::MAX_CLIPBOARD_BYTES);
    let mut bytes = Vec::with_capacity(estimated);
    // DROPFILES 头（20 字节，小端序）
    bytes.extend_from_slice(&(DROPFILES_HEADER_BYTES as u32).to_le_bytes()); // pFiles
    bytes.extend_from_slice(&0i32.to_le_bytes()); // pt.x
    bytes.extend_from_slice(&0i32.to_le_bytes()); // pt.y
    bytes.extend_from_slice(&0u32.to_le_bytes()); // fNC
    bytes.extend_from_slice(&1u32.to_le_bytes()); // fWide = TRUE

    for path in paths {
        append_path_utf16le(path, &mut bytes)?;
        bytes.extend_from_slice(&0u16.to_le_bytes());
    }
    // 双空终止符
    bytes.extend_from_slice(&0u16.to_le_bytes());

    Ok(bytes)
}

/// 解析 Win32 `CF_HDROP` 二进制载荷为路径列表（支持纯 UTF-16 `fWide != 0` 与兼容 ANSI 解码）。
///
/// # Errors
/// 当载荷超限、头部长度不足、`pFiles` 越界、UTF-16 字节长度非偶数或未包含任何有效路径时返回 [`PlatformError::Window`]。
pub fn parse_cf_hdrop_payload(bytes: &[u8]) -> Result<Vec<PathBuf>, PlatformError> {
    if bytes.len() > crate::clipboard::MAX_CLIPBOARD_BYTES {
        return Err(PlatformError::Window(
            "CF_HDROP payload exceeds maximum clipboard size".to_string(),
        ));
    }
    if bytes.len() < DROPFILES_HEADER_BYTES {
        return Err(PlatformError::Window(
            "CF_HDROP payload is shorter than DROPFILES header".to_string(),
        ));
    }
    let p_files = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let f_wide = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    if p_files < DROPFILES_HEADER_BYTES || p_files >= bytes.len() {
        return Err(PlatformError::Window(
            "CF_HDROP pFiles offset is out of bounds".to_string(),
        ));
    }
    let body = &bytes[p_files..];
    let mut paths = Vec::new();
    if f_wide != 0 {
        if body.len() % 2 != 0 {
            return Err(PlatformError::Window(
                "UTF-16 CF_HDROP body byte length must be even".to_string(),
            ));
        }
        let mut current = Vec::new();
        for chunk in body.chunks_exact(2) {
            let unit = u16::from_le_bytes([chunk[0], chunk[1]]);
            if unit == 0 {
                if current.is_empty() {
                    break;
                }
                if paths.len() >= MAX_CF_HDROP_PATHS {
                    return Err(PlatformError::Window(
                        "CF_HDROP payload exceeds maximum path count".to_string(),
                    ));
                }
                paths.push(PathBuf::from(String::from_utf16_lossy(&current)));
                current.clear();
            } else {
                current.push(unit);
            }
        }
    } else {
        let mut current = Vec::new();
        for &byte in body {
            if byte == 0 {
                if current.is_empty() {
                    break;
                }
                if paths.len() >= MAX_CF_HDROP_PATHS {
                    return Err(PlatformError::Window(
                        "CF_HDROP payload exceeds maximum path count".to_string(),
                    ));
                }
                paths.push(PathBuf::from(
                    String::from_utf8_lossy(&current).into_owned(),
                ));
                current.clear();
            } else {
                current.push(byte);
            }
        }
    }
    if paths.is_empty() {
        return Err(PlatformError::Window(
            "CF_HDROP payload contains no paths".to_string(),
        ));
    }
    Ok(paths)
}

/// 发起原生向外文件拖出操作（向后兼容入口）。
///
/// - **Windows**：校验请求并编码纯 UTF-16 `CF_HDROP` 载荷后，在当前 STA 线程上通过 OLE
///   `IDataObject`、`IDropSource` 与 `DoDragDrop` 阻塞执行系统拖放协商。
/// - **非 Windows**：完成请求合法性校验后返回 `Ok(OutboundFileDragOutcome::Unsupported)`。
///
/// # Errors
/// 当请求非法或 Windows OLE/COM 调用失败时返回 [`PlatformError::Window`]。
pub fn begin_outbound_file_drag(
    request: &OutboundFileDragRequest,
) -> Result<OutboundFileDragOutcome, PlatformError> {
    request.validate()?;
    let payload = build_cf_hdrop_payload(&request.paths)?;
    #[cfg(windows)]
    {
        let encoded = win32::EncodedOutboundFormats {
            hdrop: Some(payload),
            unicode_text: None,
            url_w: None,
        };
        win32::run_ole_drag(
            encoded,
            request.allowed_effect_mask(),
            &[],
            OutboundDragModalDriver::default(),
            None,
        )
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        let _ = payload;
        crate::linux_dnd::dispatch_linux_outbound_file_drag(request)
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        let _ = payload;
        Ok(OutboundFileDragOutcome::Unsupported)
    }
}

/// Default modal fallback timer interval (16 ms) used during Win32 OLE `DoDragDrop`
/// so the persistent drag proxy ghost window stays responsive even when the pointer is idle.
pub const DEFAULT_DRAG_MODAL_TIMER_INTERVAL_MS: u32 = 16;

/// Real-time modal driver configuration for [`begin_outbound_drag_with_driver`].
///
/// Drives the persistent `GhostPurpose::DragProxy` window directly inside `QueryContinueDrag`,
/// `GiveFeedback`, and the `16ms` modal timer instead of buffering feedback until `DoDragDrop`
/// returns. Keeps `IDragSourceHelper` disabled by default to avoid double-shadow artifacts.
/// Real-time pointer position callback invoked during the OLE `DoDragDrop` modal loop.
pub type DragModalPointerCallback = Box<dyn FnMut((i32, i32))>;

pub struct OutboundDragModalDriver {
    /// Optional native ghost window handle (`HWND` on Windows) moved in real time during the modal loop.
    pub ghost_hwnd: Option<isize>,
    /// Physical pixel offset from the cursor hotspot to the ghost window top-left corner.
    pub ghost_cursor_offset: (i32, i32),
    /// Disables system `IDragSourceHelper` (`SHDRAGIMAGE`) to prevent double-shadow with the self-drawn ghost window.
    pub disable_drag_source_helper: bool,
    /// Modal fallback timer interval in milliseconds (defaults to `16` ms).
    pub timer_interval_ms: u32,
    /// Optional real-time pointer position callback invoked in `QueryContinueDrag`, `GiveFeedback`, and the `16ms` timer.
    pub on_pointer_move: Option<DragModalPointerCallback>,
}

impl Default for OutboundDragModalDriver {
    fn default() -> Self {
        Self {
            ghost_hwnd: None,
            ghost_cursor_offset: (14, 18),
            disable_drag_source_helper: true,
            timer_interval_ms: DEFAULT_DRAG_MODAL_TIMER_INTERVAL_MS,
            on_pointer_move: None,
        }
    }
}

impl core::fmt::Debug for OutboundDragModalDriver {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("OutboundDragModalDriver")
            .field("ghost_hwnd", &self.ghost_hwnd)
            .field("ghost_cursor_offset", &self.ghost_cursor_offset)
            .field(
                "disable_drag_source_helper",
                &self.disable_drag_source_helper,
            )
            .field("timer_interval_ms", &self.timer_interval_ms)
            .field("has_on_pointer_move", &self.on_pointer_move.is_some())
            .finish()
    }
}

impl OutboundDragModalDriver {
    /// Attaches a native persistent ghost window handle and physical cursor offset.
    #[must_use]
    pub fn with_ghost_hwnd(mut self, hwnd: isize, offset: (i32, i32)) -> Self {
        self.ghost_hwnd = (hwnd != 0).then_some(hwnd);
        self.ghost_cursor_offset = offset;
        self
    }

    /// Attaches a real-time pointer position callback for modal loop tracking.
    #[must_use]
    pub fn with_on_pointer_move(mut self, cb: DragModalPointerCallback) -> Self {
        self.on_pointer_move = Some(cb);
        self
    }
}

/// 发起支持多形态标准载荷（`Files` / `Text` / `Url`）与 `30ms` 外部目标反馈探测的原生外拖。
///
/// `on_feedback` 在 Windows 外拖期间按 `30ms` 间隔实时接收结构化 [`ExternalDragFeedback`]，
/// 包含目标进程名、`GetCursorInfo(IDC_NO)` 与 UIPI 禁止态原因，可直接驱动 `DragFeedbackHud`。
///
/// # Errors
/// 当请求载荷非法或 Windows OLE/COM 调用失败时返回 [`PlatformError::Window`]。
pub fn begin_outbound_drag(
    request: &OutboundDragRequest,
    on_feedback: Option<Box<dyn FnMut(ExternalDragFeedback)>>,
) -> Result<OutboundFileDragOutcome, PlatformError> {
    begin_outbound_drag_with_driver(request, OutboundDragModalDriver::default(), on_feedback)
}

/// Starts a native outbound drag with a real-time [`OutboundDragModalDriver`] that drives the
/// persistent drag proxy ghost window and dispatches feedback immediately during the modal loop.
///
/// # Errors
/// Returns [`PlatformError::Window`] if the request is invalid or OS drag initialization fails.
pub fn begin_outbound_drag_with_driver(
    request: &OutboundDragRequest,
    driver: OutboundDragModalDriver,
    on_feedback: Option<Box<dyn FnMut(ExternalDragFeedback)>>,
) -> Result<OutboundFileDragOutcome, PlatformError> {
    request.validate()?;
    let hdrop = if request.payload.files.is_empty() {
        None
    } else {
        Some(build_cf_hdrop_payload(&request.payload.files)?)
    };
    let url_w = match request.payload.url.as_deref() {
        Some(url) if !url.is_empty() => Some(encode_uniform_resource_locator_w(url)?),
        _ => None,
    };
    let fallback_text = request
        .payload
        .text
        .as_deref()
        .filter(|s| !s.is_empty())
        .or(request.payload.url.as_deref().filter(|s| !s.is_empty()));
    let unicode_text = match fallback_text {
        Some(text) => Some(encode_cf_unicodetext(text)?),
        None => None,
    };

    #[cfg(windows)]
    {
        let encoded = win32::EncodedOutboundFormats {
            hdrop,
            unicode_text,
            url_w,
        };
        win32::run_ole_drag(
            encoded,
            request.allowed_effect_mask(),
            &request.excluded_hwnds,
            driver,
            on_feedback,
        )
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        let _ = (hdrop, unicode_text, url_w, driver, on_feedback);
        if !request.payload.files.is_empty() {
            let file_req = OutboundFileDragRequest {
                paths: request.payload.files.clone(),
                allow_copy: request.allow_copy,
                allow_move: request.allow_move,
                allow_link: request.allow_link,
            };
            crate::linux_dnd::dispatch_linux_outbound_file_drag(&file_req)
        } else {
            Ok(OutboundFileDragOutcome::Unsupported)
        }
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        let _ = (hdrop, unicode_text, url_w, driver, on_feedback);
        Ok(OutboundFileDragOutcome::Unsupported)
    }
}

#[cfg(windows)]
mod win32 {
    //! 基于官方 `windows = "0.62.2"` crate 的 Win32 OLE 向外拖拽、COM 安全初始化与 30ms 外部反馈探测。

    use core::ffi::c_void;
    use core::mem::ManuallyDrop;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::OnceLock;
    use std::time::Instant;

    use ::windows::Win32::Foundation::{
        DATA_S_SAMEFORMATETC, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS,
        DV_E_FORMATETC, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, GlobalFree, HWND,
        OLE_E_ADVISENOTSUPPORTED, POINT, RPC_E_CHANGED_MODE, S_OK,
    };
    use ::windows::Win32::System::Com::{
        DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl,
        IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
    };
    use ::windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use ::windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
    use ::windows::Win32::System::Memory::{
        GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    use ::windows::Win32::System::Ole::{
        DROPEFFECT, DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, OleUninitialize,
    };
    use ::windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture};
    use ::windows::Win32::UI::Shell::SHCreateStdEnumFmtEtc;
    use ::windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, HWND_TOPMOST, KillTimer, SWP_NOACTIVATE, SWP_NOSIZE, SetTimer, SetWindowPos,
    };
    use ::windows::core::{BOOL, Error, HRESULT, PCWSTR, Ref, implement, s, w};

    use super::{
        COM_LOW_MANDATORY_LABEL_SDDL, ComSecurityInitStatus, OleContinueAction,
        OutboundDragModalDriver, OutboundFileDragOutcome, effect_from_win32_mask,
        evaluate_ole_continue_drag,
    };
    use crate::drag_bridge::{
        CF_HDROP_FORMAT, CF_UNICODETEXT_FORMAT, EXTERNAL_DRAG_PROBE_INTERVAL, ExternalDragFeedback,
        ProcessIntegrityLevel, UNIFORM_RESOURCE_LOCATOR_W_FORMAT_NAME, current_process_integrity,
        probe_external_drag_feedback,
    };
    use crate::overlay_host::FileDragEffect;
    use crate::window::PlatformError;
    use crate::z_order::ZOrderProbeFilter;

    /// `SDDL_REVISION_1`。
    const SDDL_REVISION_1: u32 = 1;
    /// `RPC_C_AUTHN_LEVEL_DEFAULT`（`0`）。
    const RPC_C_AUTHN_LEVEL_DEFAULT: u32 = 0;
    /// `RPC_C_IMP_LEVEL_IDENTIFY`（`2`）。
    const RPC_C_IMP_LEVEL_IDENTIFY: u32 = 2;
    /// `EOAC_NONE`（`0`）。
    const EOAC_NONE: u32 = 0;
    /// `RPC_E_TOO_LATE`（`0x80010119`）。
    const RPC_E_TOO_LATE_RAW: i32 = 0x8001_0119u32 as i32;

    type ConvertSddlFn = unsafe extern "system" fn(PCWSTR, u32, *mut *mut c_void, *mut u32) -> BOOL;
    type LocalFreeFn = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
    type CoInitializeSecurityFn = unsafe extern "system" fn(
        *const c_void,
        i32,
        *const c_void,
        *const c_void,
        u32,
        u32,
        *const c_void,
        u32,
        *const c_void,
    ) -> i32;

    fn resolve_proc<T>(dll: PCWSTR, symbol: ::windows::core::PCSTR) -> Option<T> {
        // SAFETY: 动态解析系统 DLL 导出，无需强制增加根 Cargo.toml 的 Win32_Security feature。
        unsafe {
            let module = GetModuleHandleW(dll).or_else(|_| LoadLibraryW(dll)).ok()?;
            let proc = GetProcAddress(module, symbol)?;
            Some(core::mem::transmute_copy(&proc))
        }
    }

    pub(super) fn init_com_low_mandatory_security() -> ComSecurityInitStatus {
        static INIT_STATUS: OnceLock<ComSecurityInitStatus> = OnceLock::new();
        *INIT_STATUS.get_or_init(|| {
            let Some(convert_sddl) = resolve_proc::<ConvertSddlFn>(
                w!("advapi32.dll"),
                s!("ConvertStringSecurityDescriptorToSecurityDescriptorW"),
            ) else {
                return ComSecurityInitStatus::Failed(-1);
            };
            let Some(local_free) = resolve_proc::<LocalFreeFn>(w!("kernel32.dll"), s!("LocalFree"))
            else {
                return ComSecurityInitStatus::Failed(-2);
            };
            let Some(co_init_sec) =
                resolve_proc::<CoInitializeSecurityFn>(w!("ole32.dll"), s!("CoInitializeSecurity"))
            else {
                return ComSecurityInitStatus::Failed(-3);
            };

            let sddl_wide: Vec<u16> = COM_LOW_MANDATORY_LABEL_SDDL
                .encode_utf16()
                .chain(core::iter::once(0))
                .collect();
            let mut sd_ptr: *mut c_void = core::ptr::null_mut();
            let mut sd_len: u32 = 0;
            // SAFETY: 将标准 SDDL 字符串转换为自包含安全描述符，并在 `CoInitializeSecurity` 返回后用 `LocalFree` 释放。
            let converted = unsafe {
                convert_sddl(
                    PCWSTR(sddl_wide.as_ptr()),
                    SDDL_REVISION_1,
                    &mut sd_ptr,
                    &mut sd_len,
                )
            }
            .as_bool();
            if !converted || sd_ptr.is_null() {
                return ComSecurityInitStatus::Failed(-4);
            }

            let hr = unsafe {
                co_init_sec(
                    sd_ptr,
                    -1,
                    core::ptr::null(),
                    core::ptr::null(),
                    RPC_C_AUTHN_LEVEL_DEFAULT,
                    RPC_C_IMP_LEVEL_IDENTIFY,
                    core::ptr::null(),
                    EOAC_NONE,
                    core::ptr::null(),
                )
            };
            unsafe {
                let _ = local_free(sd_ptr);
            }

            if hr >= 0 {
                ComSecurityInitStatus::Initialized
            } else if hr == RPC_E_TOO_LATE_RAW {
                ComSecurityInitStatus::AlreadyInitialized
            } else {
                ComSecurityInitStatus::Failed(hr)
            }
        })
    }

    pub(super) struct EncodedOutboundFormats {
        pub hdrop: Option<Vec<u8>>,
        pub unicode_text: Option<Vec<u8>>,
        pub url_w: Option<Vec<u8>>,
    }

    /// 线程级 OLE 初始化守卫：确保 `OleInitialize` 与 `OleUninitialize` 严格配对。
    struct OleDragScope {
        initialized: bool,
    }

    impl OleDragScope {
        fn enter() -> Result<Self, PlatformError> {
            // SAFETY: 在当前 UI 线程按需初始化 OLE STA 套件，返回成功时必须配对反初始化。
            match unsafe { OleInitialize(None) } {
                Ok(()) => {
                    let _ = init_com_low_mandatory_security();
                    Ok(Self { initialized: true })
                }
                Err(err) if err.code() == RPC_E_CHANGED_MODE => Err(PlatformError::Window(
                    "OleInitialize failed: thread is initialized in MTA mode".to_string(),
                )),
                Err(err) => Err(PlatformError::Window(format!(
                    "OleInitialize failed: {err}"
                ))),
            }
        }
    }

    impl Drop for OleDragScope {
        fn drop(&mut self) {
            if self.initialized {
                // SAFETY: 仅在 `OleInitialize` 成功时配对调用 `OleUninitialize`。
                unsafe {
                    OleUninitialize();
                }
            }
        }
    }

    struct FeedbackProbeState {
        source_integrity: ProcessIntegrityLevel,
        filter: ZOrderProbeFilter,
        last_probe: Option<Instant>,
        last_effect: FileDragEffect,
        last_cursor_pos: Option<(i32, i32)>,
        ghost_hwnd: Option<isize>,
        ghost_cursor_offset: (i32, i32),
        on_pointer_move: Option<super::DragModalPointerCallback>,
        callback: Option<Box<dyn FnMut(ExternalDragFeedback)>>,
    }

    impl FeedbackProbeState {
        fn sync_ghost_and_maybe_probe(&mut self, effect: FileDragEffect) {
            self.last_effect = effect;
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_err() {
                return;
            }
            let pos = (pt.x, pt.y);
            if self.last_cursor_pos != Some(pos) {
                self.last_cursor_pos = Some(pos);
                if let Some(ghost_raw) = self.ghost_hwnd.filter(|&h| h != 0) {
                    let hwnd = HWND(ghost_raw as *mut c_void);
                    let target_x = pos.0.saturating_add(self.ghost_cursor_offset.0);
                    let target_y = pos.1.saturating_add(self.ghost_cursor_offset.1);
                    let _ = unsafe {
                        SetWindowPos(
                            hwnd,
                            Some(HWND_TOPMOST),
                            target_x,
                            target_y,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOACTIVATE,
                        )
                    };
                }
                if let Some(ref mut on_move) = self.on_pointer_move {
                    on_move(pos);
                }
            }

            let Some(ref mut cb) = self.callback else {
                return;
            };
            let now = Instant::now();
            if let Some(last) = self.last_probe {
                if now.saturating_duration_since(last) < EXTERNAL_DRAG_PROBE_INTERVAL {
                    return;
                }
            }
            self.last_probe = Some(now);
            let feedback = probe_external_drag_feedback(
                pos,
                self.source_integrity,
                self.last_effect,
                &self.filter,
            );
            cb(feedback);
        }
    }

    thread_local! {
        static MODAL_PROBE_CELL: RefCell<Option<Rc<RefCell<FeedbackProbeState>>>> =
            const { RefCell::new(None) };
    }

    unsafe extern "system" fn drag_modal_timer_proc(
        _hwnd: HWND,
        _msg: u32,
        timer_id: usize,
        _time: u32,
    ) {
        crate::crash_guard::guard_ffi_callback(
            "drag_modal_timer_proc",
            || format!("timer_id={timer_id}"),
            || {
                MODAL_PROBE_CELL.with(|cell| {
                    let probe = cell.borrow().as_ref().map(Rc::clone);
                    if let Some(probe_rc) = probe {
                        if let Ok(mut state) = probe_rc.try_borrow_mut() {
                            let effect = state.last_effect;
                            state.sync_ghost_and_maybe_probe(effect);
                        }
                    }
                });
            },
            || (),
        );
    }

    struct ModalTimerGuard {
        timer_id: usize,
    }

    impl Drop for ModalTimerGuard {
        fn drop(&mut self) {
            MODAL_PROBE_CELL.with(|cell| {
                *cell.borrow_mut() = None;
            });
            if self.timer_id != 0 {
                let _ = unsafe { KillTimer(None, self.timer_id) };
            }
        }
    }

    /// OLE 拖放源实现：
    /// - 响应 `Esc` / 右键取消与左键释放投递；
    /// - `Alt+Tab` 切外部程序期间左键仍按住时保持 OLE 存活；
    /// - 每次回调即时同步常驻幽灵窗位置，并按 30ms 节流实时派发外部反馈（不延后囤积）。
    #[implement(IDropSource)]
    struct FileDropSource {
        probe: Rc<RefCell<FeedbackProbeState>>,
    }

    impl IDropSource_Impl for FileDropSource_Impl {
        fn QueryContinueDrag(
            &self,
            fescapepressed: BOOL,
            grfkeystate: MODIFIERKEYS_FLAGS,
        ) -> HRESULT {
            match evaluate_ole_continue_drag(fescapepressed.as_bool(), grfkeystate.0) {
                OleContinueAction::Cancel => DRAGDROP_S_CANCEL,
                OleContinueAction::Drop => DRAGDROP_S_DROP,
                OleContinueAction::Continue => {
                    if let Ok(mut state) = self.probe.try_borrow_mut() {
                        let effect = state.last_effect;
                        state.sync_ghost_and_maybe_probe(effect);
                    }
                    S_OK
                }
            }
        }

        fn GiveFeedback(&self, dweffect: DROPEFFECT) -> HRESULT {
            let effect = effect_from_win32_mask(dweffect.0);
            if let Ok(mut state) = self.probe.try_borrow_mut() {
                state.sync_ghost_and_maybe_probe(effect);
            }
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }

    /// 提供纯 UTF-16 `CF_HDROP`、`UniformResourceLocatorW` 与 `CF_UNICODETEXT` 的 COM `IDataObject`。
    #[implement(IDataObject)]
    struct MultiFormatDataObject {
        hdrop_payload: Option<Vec<u8>>,
        unicode_text_payload: Option<Vec<u8>>,
        url_w_payload: Option<Vec<u8>>,
        url_w_format: u16,
    }

    impl MultiFormatDataObject {
        fn make_formatetc(cf: u16) -> FORMATETC {
            FORMATETC {
                cfFormat: cf,
                ptd: core::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            }
        }

        fn payload_for_format(&self, fmt: &FORMATETC) -> Option<&[u8]> {
            if fmt.dwAspect != DVASPECT_CONTENT.0 || (fmt.tymed & (TYMED_HGLOBAL.0 as u32)) == 0 {
                return None;
            }
            if fmt.cfFormat == CF_HDROP_FORMAT {
                self.hdrop_payload.as_deref()
            } else if fmt.cfFormat == CF_UNICODETEXT_FORMAT {
                self.unicode_text_payload.as_deref()
            } else if self.url_w_format != 0 && fmt.cfFormat == self.url_w_format {
                self.url_w_payload.as_deref()
            } else {
                None
            }
        }

        fn supported_formats(&self) -> Vec<FORMATETC> {
            let mut list = Vec::with_capacity(3);
            if self.hdrop_payload.is_some() {
                list.push(Self::make_formatetc(CF_HDROP_FORMAT));
            }
            if self.url_w_format != 0 && self.url_w_payload.is_some() {
                list.push(Self::make_formatetc(self.url_w_format));
            }
            if self.unicode_text_payload.is_some() {
                list.push(Self::make_formatetc(CF_UNICODETEXT_FORMAT));
            }
            list
        }
    }

    impl IDataObject_Impl for MultiFormatDataObject_Impl {
        fn GetData(&self, pformatetcin: *const FORMATETC) -> windows_core::Result<STGMEDIUM> {
            if pformatetcin.is_null() {
                return Err(Error::from(E_INVALIDARG));
            }
            // SAFETY: 调用方遵守 COM 契约传入有效只读 `FORMATETC` 指针。
            let fmt = unsafe { &*pformatetcin };
            let Some(bytes) = self.payload_for_format(fmt) else {
                return Err(Error::from(DV_E_FORMATETC));
            };

            // SAFETY: 分配可移动 `HGLOBAL` 并将字节拷贝进去；返回 `STGMEDIUM` 时将
            // `pUnkForRelease` 置为 `None`，由接收方通过 `ReleaseStgMedium` 负责释放。
            unsafe {
                let hglobal = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len())
                    .map_err(|_| Error::from(E_OUTOFMEMORY))?;
                let dst = GlobalLock(hglobal).cast::<u8>();
                if dst.is_null() {
                    let _ = GlobalFree(Some(hglobal));
                    return Err(Error::from(E_OUTOFMEMORY));
                }
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
                let _ = GlobalUnlock(hglobal);

                Ok(STGMEDIUM {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    u: STGMEDIUM_0 { hGlobal: hglobal },
                    pUnkForRelease: ManuallyDrop::new(None),
                })
            }
        }

        fn GetDataHere(
            &self,
            _pformatetc: *const FORMATETC,
            _pmedium: *mut STGMEDIUM,
        ) -> windows_core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }

        fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
            if pformatetc.is_null() {
                return E_INVALIDARG;
            }
            // SAFETY: 调用方传入只读 `FORMATETC` 指针。
            let fmt = unsafe { &*pformatetc };
            if self.payload_for_format(fmt).is_some() {
                S_OK
            } else {
                DV_E_FORMATETC
            }
        }

        fn GetCanonicalFormatEtc(
            &self,
            _pformatectin: *const FORMATETC,
            pformatetcout: *mut FORMATETC,
        ) -> HRESULT {
            if !pformatetcout.is_null() {
                // SAFETY: 按 COM 规范将输出目标设备置空并返回 `DATA_S_SAMEFORMATETC`。
                unsafe {
                    (*pformatetcout).ptd = core::ptr::null_mut();
                }
            }
            DATA_S_SAMEFORMATETC
        }

        fn SetData(
            &self,
            _pformatetc: *const FORMATETC,
            _pmedium: *const STGMEDIUM,
            _frelease: BOOL,
        ) -> windows_core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }

        fn EnumFormatEtc(&self, dwdirection: u32) -> windows_core::Result<IEnumFORMATETC> {
            if dwdirection == DATADIR_GET.0 as u32 {
                let formats = self.supported_formats();
                // SAFETY: `formats` 在本次调用期间有效，`SHCreateStdEnumFmtEtc` 内部会深拷贝数组。
                unsafe { SHCreateStdEnumFmtEtc(&formats) }
            } else {
                Err(Error::from(E_NOTIMPL))
            }
        }

        fn DAdvise(
            &self,
            _pformatetc: *const FORMATETC,
            _advf: u32,
            _padvsink: Ref<'_, IAdviseSink>,
        ) -> windows_core::Result<u32> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }

        fn DUnadvise(&self, _dwconnection: u32) -> windows_core::Result<()> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }

        fn EnumDAdvise(&self) -> windows_core::Result<IEnumSTATDATA> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }
    }

    pub(super) fn run_ole_drag(
        encoded: EncodedOutboundFormats,
        allowed_effects_mask: u32,
        excluded_hwnds: &[isize],
        driver: OutboundDragModalDriver,
        on_feedback: Option<Box<dyn FnMut(ExternalDragFeedback)>>,
    ) -> Result<OutboundFileDragOutcome, PlatformError> {
        let _ole = OleDragScope::enter()?;

        let url_w_format = if encoded.url_w.is_some() {
            let wide: Vec<u16> = UNIFORM_RESOURCE_LOCATOR_W_FORMAT_NAME
                .encode_utf16()
                .chain(core::iter::once(0))
                .collect();
            unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) as u16 }
        } else {
            0
        };

        let data_object: IDataObject = MultiFormatDataObject {
            hdrop_payload: encoded.hdrop,
            unicode_text_payload: encoded.unicode_text,
            url_w_payload: encoded.url_w,
            url_w_format,
        }
        .into();

        // Keep `IDragSourceHelper` disabled (`driver.disable_drag_source_helper`) so the Shell
        // never spawns a competing `SHDRAGIMAGE` alongside our persistent `DragProxy` ghost window.
        let _ = driver.disable_drag_source_helper;

        let mut filter = ZOrderProbeFilter::for_current_process()
            .with_excluded_hwnds(excluded_hwnds.iter().copied());
        if let Some(ghost_raw) = driver.ghost_hwnd.filter(|&h| h != 0) {
            filter = filter.with_excluded_hwnds([ghost_raw]);
        }
        let probe = Rc::new(RefCell::new(FeedbackProbeState {
            source_integrity: current_process_integrity(),
            filter,
            last_probe: None,
            last_effect: FileDragEffect::None,
            last_cursor_pos: None,
            ghost_hwnd: driver.ghost_hwnd,
            ghost_cursor_offset: driver.ghost_cursor_offset,
            on_pointer_move: driver.on_pointer_move,
            callback: on_feedback,
        }));
        let drop_source: IDropSource = FileDropSource {
            probe: Rc::clone(&probe),
        }
        .into();
        let mut final_effect = DROPEFFECT(0);

        MODAL_PROBE_CELL.with(|cell| {
            *cell.borrow_mut() = Some(Rc::clone(&probe));
        });
        let interval_ms = driver.timer_interval_ms.max(8);
        let timer_id = unsafe { SetTimer(None, 0, interval_ms, Some(drag_modal_timer_proc)) };
        let _timer_guard = ModalTimerGuard { timer_id };

        // `DoDragDrop` 会在主线程接管 Win32 同步模态消息泵，挂载 RAII 模态守卫防止看门狗误判卡死，
        // 并确保即使回调 panic unwind 也能恢复主循环阶段。
        let _modal_guard = crate::heartbeat::MainLoopHeartbeat::global().enter_modal_guard();

        // 在调用 `DoDragDrop` 前隔离 `WM_CAPTURECHANGED` -> `CaptureLost` 并主动释放源窗口捕获，
        // 避免 OLE 接管鼠标捕获时触发伪 `CaptureLost` 误杀应用层拖拽会话。
        let _capture_guard = crate::backend::enter_outbound_drag_capture_isolation();
        // SAFETY: 在当前 UI 线程释放可能由源窗口持有的鼠标捕获；`_capture_guard` 会抑制由此重入的 `CaptureLost`。
        if !unsafe { GetCapture() }.is_invalid() {
            let _ = unsafe { ReleaseCapture() };
        }

        // SAFETY: `data_object` 与 `drop_source` 为合法 COM 对象，`final_effect` 为有效输出指针，
        // 且当前线程已由 `_ole` 确保处于 OLE STA 状态。
        let hr = unsafe {
            DoDragDrop(
                &data_object,
                &drop_source,
                DROPEFFECT(allowed_effects_mask),
                &mut final_effect,
            )
        };

        if hr == DRAGDROP_S_DROP {
            match effect_from_win32_mask(final_effect.0) {
                FileDragEffect::None => Ok(OutboundFileDragOutcome::Cancelled),
                effect => Ok(OutboundFileDragOutcome::Completed(effect)),
            }
        } else if hr == DRAGDROP_S_CANCEL {
            Ok(OutboundFileDragOutcome::Cancelled)
        } else {
            Err(PlatformError::Window(format!(
                "DoDragDrop failed with HRESULT 0x{:08X}",
                hr.0 as u32
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_and_parse_cf_hdrop_payload_roundtrip_unicode_without_mojibake() {
        // 使用 Unicode 转义测试含中文路径的纯 UTF-16 CF_HDROP 往返无乱码，同时满足英文代码守卫。
        let paths = vec![
            PathBuf::from("C:\\Projects\\My Assets\\\u{4E2D}\u{6587}\u{7D20}\u{6750}.png"),
            PathBuf::from("D:\\Archive\\sample_\u{6D4B}\u{8BD5}_01.webp"),
        ];
        let payload = build_cf_hdrop_payload(&paths).expect("valid payload");

        assert!(payload.len() > DROPFILES_HEADER_BYTES);
        // 核对 DROPFILES 20 字节头（尤其 fWide == 1）
        assert_eq!(
            u32::from_le_bytes(payload[0..4].try_into().unwrap()),
            DROPFILES_HEADER_BYTES as u32
        );
        assert_eq!(i32::from_le_bytes(payload[4..8].try_into().unwrap()), 0);
        assert_eq!(i32::from_le_bytes(payload[8..12].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(payload[12..16].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(payload[16..20].try_into().unwrap()), 1);

        let parsed = parse_cf_hdrop_payload(&payload).expect("roundtrip parse");
        assert_eq!(parsed, paths);
    }

    #[test]
    fn cf_hdrop_rejects_empty_nul_and_corrupted_buffers() {
        assert!(build_cf_hdrop_payload(&[]).is_err());
        assert!(build_cf_hdrop_payload(&[PathBuf::from("")]).is_err());
        assert!(build_cf_hdrop_payload(&[PathBuf::from("bad\0path.txt")]).is_err());
        // 截断头部或非法偏移必须返回错误
        assert!(parse_cf_hdrop_payload(&[0u8; 10]).is_err());
        let mut bad_offset = vec![0u8; 24];
        bad_offset[0..4].copy_from_slice(&100u32.to_le_bytes());
        assert!(parse_cf_hdrop_payload(&bad_offset).is_err());
    }

    #[test]
    fn ole_continue_drag_keeps_alive_during_alt_tab_and_cancels_on_esc_or_right_click() {
        // Alt+Tab 期间左键仍按住 -> 保持 OLE 存活
        assert_eq!(
            evaluate_ole_continue_drag(false, MK_LBUTTON_MASK | MK_ALT_MASK),
            OleContinueAction::Continue
        );
        // 普通左键按住 -> 保持存活
        assert_eq!(
            evaluate_ole_continue_drag(false, MK_LBUTTON_MASK | MK_CONTROL_MASK),
            OleContinueAction::Continue
        );
        // 松开左键 -> 提交 Drop
        assert_eq!(
            evaluate_ole_continue_drag(false, MK_ALT_MASK),
            OleContinueAction::Drop
        );
        // 按下 Esc -> 立即取消
        assert_eq!(
            evaluate_ole_continue_drag(true, MK_LBUTTON_MASK),
            OleContinueAction::Cancel
        );
        // 按下右键 -> 立即取消
        assert_eq!(
            evaluate_ole_continue_drag(false, MK_LBUTTON_MASK | MK_RBUTTON_MASK),
            OleContinueAction::Cancel
        );
    }

    #[test]
    fn request_maps_effect_masks_and_rejects_invalid_requests() {
        let mut req = OutboundFileDragRequest {
            paths: vec![PathBuf::from("C:\\tmp\\a.txt")],
            allow_copy: true,
            allow_move: true,
            allow_link: true,
        };
        assert_eq!(
            req.allowed_effect_mask(),
            DROPEFFECT_COPY_MASK | DROPEFFECT_MOVE_MASK | DROPEFFECT_LINK_MASK
        );
        assert!(req.validate().is_ok());

        req.allow_move = false;
        assert_eq!(
            req.allowed_effect_mask(),
            DROPEFFECT_COPY_MASK | DROPEFFECT_LINK_MASK
        );

        let no_effects = OutboundFileDragRequest {
            paths: vec![PathBuf::from("C:\\tmp\\a.txt")],
            allow_copy: false,
            allow_move: false,
            allow_link: false,
        };
        assert_eq!(no_effects.allowed_effect_mask(), DROPEFFECT_NONE_MASK);
        assert!(no_effects.validate().is_err());
        assert!(begin_outbound_file_drag(&no_effects).is_err());

        let no_paths = OutboundFileDragRequest::new(Vec::new());
        assert!(no_paths.validate().is_err());
        assert!(begin_outbound_file_drag(&no_paths).is_err());
    }

    #[test]
    fn outbound_multi_format_request_validates_text_and_url() {
        let valid_url = OutboundDragRequest::new(PlatformDragPayload::from_url(
            "https://example.com/resource",
        ));
        assert!(valid_url.validate().is_ok());

        let invalid_url = OutboundDragRequest::new(PlatformDragPayload {
            url: Some("not-a-valid-url".to_string()),
            ..PlatformDragPayload::default()
        });
        assert!(invalid_url.validate().is_err());

        let empty = OutboundDragRequest::new(PlatformDragPayload::default());
        assert!(empty.validate().is_err());
    }

    #[test]
    fn effect_mask_maps_back_to_file_drag_effect() {
        assert_eq!(
            effect_from_win32_mask(DROPEFFECT_NONE_MASK),
            FileDragEffect::None
        );
        assert_eq!(
            effect_from_win32_mask(DROPEFFECT_COPY_MASK),
            FileDragEffect::Copy
        );
        assert_eq!(
            effect_from_win32_mask(DROPEFFECT_MOVE_MASK),
            FileDragEffect::Move
        );
        assert_eq!(
            effect_from_win32_mask(DROPEFFECT_LINK_MASK),
            FileDragEffect::Link
        );
    }

    #[test]
    fn cf_hdrop_rejects_oversized_payload_and_path_count() {
        let oversized = vec![0u8; crate::clipboard::MAX_CLIPBOARD_BYTES + 2];
        assert!(parse_cf_hdrop_payload(&oversized).is_err());

        let too_many_paths = vec![PathBuf::from("a"); MAX_CF_HDROP_PATHS + 1];
        assert!(build_cf_hdrop_payload(&too_many_paths).is_err());
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_outbound_drag_returns_unsupported() {
        let req = OutboundFileDragRequest::new(vec![PathBuf::from("/tmp/example.png")]);
        assert_eq!(
            begin_outbound_file_drag(&req).expect("non-windows fallback"),
            OutboundFileDragOutcome::Unsupported
        );
        assert_eq!(
            init_com_low_mandatory_security(),
            ComSecurityInitStatus::Unsupported
        );
    }

    #[test]
    fn outbound_drag_modal_driver_disables_drag_source_helper_and_uses_16ms_timer() {
        let driver = OutboundDragModalDriver::default()
            .with_ghost_hwnd(0x1234, (12, 16))
            .with_on_pointer_move(Box::new(|_| {}));
        assert!(driver.disable_drag_source_helper);
        assert_eq!(driver.timer_interval_ms, 16);
        assert_eq!(driver.ghost_hwnd, Some(0x1234));
        assert_eq!(driver.ghost_cursor_offset, (12, 16));
        assert!(driver.on_pointer_move.is_some());

        let zero_hwnd_driver = OutboundDragModalDriver::default().with_ghost_hwnd(0, (0, 0));
        assert_eq!(zero_hwnd_driver.ghost_hwnd, None);
    }
}
