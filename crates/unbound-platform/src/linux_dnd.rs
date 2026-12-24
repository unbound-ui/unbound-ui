//! Linux 跨应用文件拖放（RFC 2483 `text/uri-list`）与 ADR 0023 跨窗标签撕裂纯逻辑层。
//!
//! 跨平台编译、零外部显示依赖，完整覆盖：
//! - RFC 2483 `text/uri-list` 往返编解码（注释过滤、百分号编解码、空格与 CJK UTF-8 路径）；
//! - ADR 0023 跨窗标签撕裂私有 MIME 载荷序列化与落点二元状态机（跨窗停靠 / 窗外独立成窗 / 取消还原）；
//! - Linux 向外文件拖出后端钩子注册（供 Wayland `wl_data_device` 与 X11 XDND 挂载）。

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use crate::ole_drag::{OutboundFileDragOutcome, OutboundFileDragRequest};
use crate::portal_logic::decode_file_uri;
use crate::window::PlatformError;

/// 标准跨应用文件拖放 MIME 类型（RFC 2483）。
pub const URI_LIST_MIME: &str = "text/uri-list";

/// 框架私有跨窗标签撕裂 MIME 类型（ADR 0023，同进程跨窗识别）。
pub const UNBOUND_TAB_TEAR_MIME: &str = "application/x-unbound-tab-tearout";

/// 单次 `text/uri-list` 解码允许的最大路径条目数，防止恶意载荷耗尽内存。
const MAX_URI_LIST_ENTRIES: usize = 65_536;

/// 按 RFC 3986 对本地绝对路径执行百分号编码并直接写入输出缓冲（保留 `/` 与安全路径字符）。
fn append_percent_encoded_path(out: &mut String, path: &str) {
    for &b in path.as_bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
}

/// 将本地文件路径列表编码为符合 RFC 2483 规范的 `text/uri-list` 载荷（CRLF 结尾）。
#[must_use]
pub fn encode_uri_list(paths: &[PathBuf]) -> String {
    let estimated = paths.len().saturating_mul(64);
    let mut out = String::with_capacity(estimated);
    for path in paths {
        let s = path.to_string_lossy();
        if s.is_empty() {
            continue;
        }
        out.push_str("file://");
        if !s.starts_with('/') {
            out.push('/');
        }
        append_percent_encoded_path(&mut out, &s);
        out.push_str("\r\n");
    }
    out
}

/// 解析 RFC 2483 `text/uri-list` 载荷为本地文件路径列表。
///
/// 自动忽略空行与 `#` 注释行，执行百分号解码并过滤非本地 `file://` URI；
/// 超出 [`crate::clipboard::MAX_CLIPBOARD_BYTES`] 的载荷直接拒绝，条目数受上限保护。
#[must_use]
pub fn decode_uri_list(raw: &str) -> Vec<PathBuf> {
    if raw.len() > crate::clipboard::MAX_CLIPBOARD_BYTES {
        return Vec::new();
    }
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(decode_file_uri)
        .take(MAX_URI_LIST_ENTRIES)
        .collect()
}

/// ADR 0023 跨窗标签撕裂私有 MIME 载荷。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabTearPayload {
    /// 源窗口标识。
    pub source_window_id: u64,
    /// 被撕裂的标签页 ID。
    pub tab_id: u64,
    /// 标签标题（供拖拽预览或新窗标题使用）。
    pub title: String,
}

impl TabTearPayload {
    /// 编码为紧凑 UTF-8 载荷字符串。
    #[must_use]
    pub fn encode(&self) -> String {
        format!("{}\t{}\t{}", self.source_window_id, self.tab_id, self.title)
    }

    /// 从私有 MIME 载荷解码；格式非法时返回 `None`。
    #[must_use]
    pub fn decode(raw: &str) -> Option<Self> {
        let mut parts = raw.splitn(3, '\t');
        let source_window_id = parts.next()?.parse::<u64>().ok()?;
        let tab_id = parts.next()?.parse::<u64>().ok()?;
        let title = parts.next()?.to_owned();
        Some(Self {
            source_window_id,
            tab_id,
            title,
        })
    }
}

/// 跨窗标签撕裂拖拽结束后的最终语义结果（ADR 0023 落点二元语义 + 取消还原）。
#[derive(Clone, Debug, PartialEq)]
pub enum TabTearDropOutcome {
    /// 落入同进程另一窗口停靠区，由目标窗口合入该标签。
    DockIntoWindow {
        /// 目标窗口 ID。
        target_window_id: u64,
        /// 目标窗口内的局部逻辑 X 坐标。
        local_x: f64,
        /// 目标窗口内的局部逻辑 Y 坐标。
        local_y: f64,
        /// 标签载荷。
        payload: TabTearPayload,
    },
    /// 释放于本进程窗口之外且未取消，独立生成新顶层窗口。
    SpawnNewWindow {
        /// 可选的释放点屏幕物理坐标（X11 提供；Wayland 为 `None` 由合成器摆放）。
        screen_pos: Option<(i32, i32)>,
        /// 标签载荷。
        payload: TabTearPayload,
    },
    /// 用户按下 `Esc` 或右键取消，恢复源窗口原标签位。
    Cancelled,
}

/// ADR 0023 跨窗标签撕裂状态机（纯逻辑可单测）。
#[derive(Clone, Debug, Default)]
pub struct TabTearDragState {
    active: Option<TabTearPayload>,
    hovered_target: Option<(u64, f64, f64)>,
}

impl TabTearDragState {
    /// 当前是否处于活跃的标签撕裂拖拽中。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// 超过撕裂阈值后启动一次原生跨窗标签拖拽。
    pub fn start(&mut self, payload: TabTearPayload) {
        self.active = Some(payload);
        self.hovered_target = None;
    }

    /// 指针拖入同进程某个目标窗口的客户区。
    pub fn enter_window(&mut self, target_window_id: u64, local_x: f64, local_y: f64) {
        if self.active.is_some() {
            self.hovered_target = Some((target_window_id, local_x, local_y));
        }
    }

    /// 指针在当前悬停目标窗口内移动。
    pub fn motion(&mut self, local_x: f64, local_y: f64) {
        if let Some((_, x, y)) = &mut self.hovered_target {
            *x = local_x;
            *y = local_y;
        }
    }

    /// 指针离开指定目标窗口。
    pub fn leave_window(&mut self, window_id: u64) {
        if self
            .hovered_target
            .is_some_and(|(id, _, _)| id == window_id)
        {
            self.hovered_target = None;
        }
    }

    /// 目标窗口接受了本次跨窗投递。
    pub fn finish_accepted(&mut self) -> Option<TabTearDropOutcome> {
        let payload = self.active.take()?;
        let (target_window_id, local_x, local_y) = self.hovered_target.take()?;
        Some(TabTearDropOutcome::DockIntoWindow {
            target_window_id,
            local_x,
            local_y,
            payload,
        })
    }

    /// 拖拽在未取消情况下结束但无同进程窗口接受，触发窗外独立成窗。
    pub fn finish_unaccepted(
        &mut self,
        screen_pos: Option<(i32, i32)>,
    ) -> Option<TabTearDropOutcome> {
        let payload = self.active.take()?;
        self.hovered_target = None;
        Some(TabTearDropOutcome::SpawnNewWindow {
            screen_pos,
            payload,
        })
    }

    /// 用户按下 `Esc` 或右键取消拖拽，还原源窗口原标签位。
    pub fn cancel(&mut self) -> Option<TabTearDropOutcome> {
        self.active.take()?;
        self.hovered_target = None;
        Some(TabTearDropOutcome::Cancelled)
    }
}

/// Linux 原生向外文件拖出后端钩子（由活跃的 Wayland 或 X11 会话注册）。
pub trait LinuxOutboundDragBackend: Send + Sync {
    /// 发起一次向外文件拖出并协商最终效果。
    ///
    /// # Errors
    /// 平台拖放会话初始化失败时返回 [`PlatformError`]。
    fn begin_file_drag(
        &self,
        request: &OutboundFileDragRequest,
    ) -> Result<OutboundFileDragOutcome, PlatformError>;
}

static LINUX_OUTBOUND_DRAG: OnceLock<Mutex<Option<Arc<dyn LinuxOutboundDragBackend>>>> =
    OnceLock::new();

/// 注册或注销当前活跃 Linux 显示会话的向外文件拖出处理器。
pub fn register_linux_outbound_drag(backend: Option<Arc<dyn LinuxOutboundDragBackend>>) {
    let lock = LINUX_OUTBOUND_DRAG.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = backend;
    }
}

/// 将向外文件拖出请求分派至当前活跃 Linux 显示后端；无活跃窗口会话时返回 `Unsupported`。
///
/// # Errors
/// 透传底层后端的拖放初始化错误。
pub fn dispatch_linux_outbound_file_drag(
    request: &OutboundFileDragRequest,
) -> Result<OutboundFileDragOutcome, PlatformError> {
    let lock = LINUX_OUTBOUND_DRAG.get_or_init(|| Mutex::new(None));
    let Some(backend) = lock.lock().ok().and_then(|g| g.clone()) else {
        return Ok(OutboundFileDragOutcome::Unsupported);
    };
    backend.begin_file_drag(request)
}

/// 带防误触外拖门控的 Linux 文件外拖派发入口：
/// 须上层 `DragGuardSession::can_start_outbound_external_drag` 返回 `true` 才允许拉起 XDND/Wayland 外拖。
///
/// # Errors
/// 透传底层后端的拖放初始化错误。
pub fn dispatch_linux_outbound_file_drag_guarded(
    request: &OutboundFileDragRequest,
    guard_allows_outbound: bool,
) -> Result<OutboundFileDragOutcome, PlatformError> {
    if !guard_allows_outbound {
        return Ok(OutboundFileDragOutcome::Cancelled);
    }
    dispatch_linux_outbound_file_drag(request)
}

/// Premultiplied or straight RGBA8 bitmap attached to Wayland `wl_data_device::start_drag`
/// as the compositor-tracked `icon` surface fallback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DragIconBitmap {
    /// Bitmap width in physical pixels.
    pub width: u32,
    /// Bitmap height in physical pixels.
    pub height: u32,
    /// Hotspot offset inside the bitmap.
    pub hotspot: (i32, i32),
    /// Straight RGBA8 pixel bytes (`width * height * 4`).
    pub rgba8: Vec<u8>,
}

impl DragIconBitmap {
    /// Converts straight `RGBA8` pixels into Wayland `wl_shm::Format::Argb8888`
    /// (little-endian premultiplied `BGRA` byte order). Returns `None` if dimensions
    /// are zero or the byte buffer length does not match `width * height * 4`.
    #[must_use]
    pub fn to_premultiplied_argb8888(&self) -> Option<Vec<u8>> {
        let expected_len = (self.width as usize)
            .checked_mul(self.height as usize)?
            .checked_mul(4)?;
        if expected_len == 0 || self.rgba8.len() != expected_len {
            return None;
        }
        let mut out = vec![0u8; expected_len];
        for (src_px, dst_px) in self.rgba8.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
            let a = u16::from(src_px[3]);
            let r = ((u16::from(src_px[0]) * a + 127) / 255) as u8;
            let g = ((u16::from(src_px[1]) * a + 127) / 255) as u8;
            let b = ((u16::from(src_px[2]) * a + 127) / 255) as u8;
            dst_px[0] = b;
            dst_px[1] = g;
            dst_px[2] = r;
            dst_px[3] = src_px[3];
        }
        Some(out)
    }
}

static ACTIVE_DRAG_ICON: OnceLock<Mutex<Option<DragIconBitmap>>> = OnceLock::new();

/// Sets or clears the active Linux drag icon bitmap used by `wl_data_device::start_drag`.
pub fn set_active_drag_icon_bitmap(icon: Option<DragIconBitmap>) {
    let lock = ACTIVE_DRAG_ICON.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = icon;
    }
}

/// Returns a clone of the currently staged Linux drag icon bitmap, if any.
#[must_use]
pub fn active_drag_icon_bitmap() -> Option<DragIconBitmap> {
    let lock = ACTIVE_DRAG_ICON.get_or_init(|| Mutex::new(None));
    lock.lock().ok().and_then(|g| g.clone())
}

/// Action emitted by [`XdndSourceState`] for the X11 backend to dispatch over XCB.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XdndSourceAction {
    /// Send `XdndEnter` to `target_window` (version `xdnd_version`).
    SendEnter {
        target_window: u32,
        xdnd_version: u8,
    },
    /// Send `XdndPosition` to `target_window` at `(root_x, root_y)`.
    SendPosition {
        target_window: u32,
        root_x: i16,
        root_y: i16,
    },
    /// Send `XdndLeave` to `target_window`.
    SendLeave { target_window: u32 },
    /// Send `XdndDrop` to `target_window`.
    SendDrop { target_window: u32 },
    /// Finish the XDND session with the resolved [`OutboundFileDragOutcome`].
    Finish(OutboundFileDragOutcome),
}

/// Pure state machine for X11 XDND source-side negotiation (`XdndEnter` / `XdndPosition` /
/// `XdndStatus` / `XdndDrop` / `XdndFinished`).
#[derive(Clone, Debug, Default)]
pub struct XdndSourceState {
    active: bool,
    source_window: u32,
    current_target: Option<u32>,
    target_version: u8,
    accepted_by_target: bool,
    accepted_action_atom: u32,
    awaiting_finished: bool,
    /// 上层防误触守卫是否已放行 XDND 系统外拖交棒。
    outbound_guard_allowed: bool,
    excluded_windows: Vec<u32>,
}

impl XdndSourceState {
    /// Starts an XDND source negotiation session from `source_window`, excluding ghost windows.
    pub fn begin(&mut self, source_window: u32, excluded_windows: Vec<u32>) {
        self.active = true;
        self.source_window = source_window;
        self.current_target = None;
        self.target_version = 0;
        self.accepted_by_target = false;
        self.accepted_action_atom = 0;
        self.awaiting_finished = false;
        self.outbound_guard_allowed = true;
        self.excluded_windows = excluded_windows;
    }

    /// 以防误触门控初始闭锁态启动 XDND 外拖源状态机，须经 [`Self::set_outbound_guard_allowed`] 放行。
    pub fn begin_guarded(&mut self, source_window: u32, excluded_windows: Vec<u32>) {
        self.begin(source_window, excluded_windows);
        self.outbound_guard_allowed = false;
    }

    /// 同步上层 `DragGuardSession::can_start_outbound_external_drag` 外拖交棒门控状态。
    pub fn set_outbound_guard_allowed(&mut self, allowed: bool) {
        self.outbound_guard_allowed = allowed;
    }

    /// 返回当前是否已获防误触守卫放行 XDND 外拖协议协商。
    #[must_use]
    pub const fn is_outbound_guard_allowed(&self) -> bool {
        self.outbound_guard_allowed
    }

    /// Returns `true` while an XDND source drag session is active.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Returns the currently hovered XDND target window, if any.
    #[must_use]
    pub const fn current_target(&self) -> Option<u32> {
        self.current_target
    }

    /// Advances source negotiation when the pointer moves over `target_window` (`None` or
    /// non-XDND-aware when `target_xdnd_version == 0`). Excluded ghost XIDs are ignored.
    pub fn on_pointer_motion(
        &mut self,
        target_window: Option<u32>,
        target_xdnd_version: u8,
        root_x: i16,
        root_y: i16,
    ) -> Vec<XdndSourceAction> {
        if !self.active || self.awaiting_finished || !self.outbound_guard_allowed {
            return Vec::new();
        }
        let valid_target = target_window
            .filter(|w| *w != 0 && target_xdnd_version > 0 && !self.excluded_windows.contains(w));
        let mut actions = Vec::new();
        if self.current_target != valid_target {
            if let Some(prev) = self.current_target.take() {
                actions.push(XdndSourceAction::SendLeave {
                    target_window: prev,
                });
            }
            self.accepted_by_target = false;
            self.accepted_action_atom = 0;
            if let Some(next) = valid_target {
                let ver = target_xdnd_version.min(5);
                self.current_target = Some(next);
                self.target_version = ver;
                actions.push(XdndSourceAction::SendEnter {
                    target_window: next,
                    xdnd_version: ver,
                });
            }
        }
        if let Some(target) = self.current_target {
            actions.push(XdndSourceAction::SendPosition {
                target_window: target,
                root_x,
                root_y,
            });
        }
        actions
    }

    /// Records an `XdndStatus` reply from `target_window`.
    pub fn on_xdnd_status(&mut self, target_window: u32, accepted: bool, action_atom: u32) {
        if self.active && self.current_target == Some(target_window) {
            self.accepted_by_target = accepted;
            self.accepted_action_atom = if accepted { action_atom } else { 0 };
        }
    }

    /// Handles pointer button release: sends `XdndDrop` if accepted, otherwise `XdndLeave` + cancel.
    pub fn on_pointer_release(&mut self) -> Vec<XdndSourceAction> {
        if !self.active {
            return Vec::new();
        }
        let mut actions = Vec::new();
        match (self.current_target, self.accepted_by_target) {
            (Some(target), true) => {
                self.awaiting_finished = true;
                actions.push(XdndSourceAction::SendDrop {
                    target_window: target,
                });
            }
            (Some(target), false) => {
                actions.push(XdndSourceAction::SendLeave {
                    target_window: target,
                });
                self.reset();
                actions.push(XdndSourceAction::Finish(OutboundFileDragOutcome::Cancelled));
            }
            (None, _) => {
                self.reset();
                actions.push(XdndSourceAction::Finish(OutboundFileDragOutcome::Cancelled));
            }
        }
        actions
    }

    /// Handles `XdndFinished` from `target_window` and completes the session.
    pub fn on_xdnd_finished(
        &mut self,
        target_window: u32,
        accepted: bool,
        move_action_atom: u32,
    ) -> Option<OutboundFileDragOutcome> {
        if !self.active || self.current_target != Some(target_window) {
            return None;
        }
        let effect =
            if accepted && self.accepted_action_atom == move_action_atom && move_action_atom != 0 {
                crate::overlay_host::FileDragEffect::Move
            } else {
                crate::overlay_host::FileDragEffect::Copy
            };
        self.reset();
        if accepted {
            Some(OutboundFileDragOutcome::Completed(effect))
        } else {
            Some(OutboundFileDragOutcome::Cancelled)
        }
    }

    /// Cancels an active XDND session (e.g. on Escape) and emits `SendLeave` + `Cancelled`.
    pub fn cancel(&mut self) -> Vec<XdndSourceAction> {
        if !self.active {
            return Vec::new();
        }
        let mut actions = Vec::new();
        if let Some(target) = self.current_target.take() {
            actions.push(XdndSourceAction::SendLeave {
                target_window: target,
            });
        }
        self.reset();
        actions.push(XdndSourceAction::Finish(OutboundFileDragOutcome::Cancelled));
        actions
    }

    fn reset(&mut self) {
        self.active = false;
        self.current_target = None;
        self.target_version = 0;
        self.accepted_by_target = false;
        self.accepted_action_atom = 0;
        self.awaiting_finished = false;
        self.excluded_windows.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_list_round_trips_spaces_cjk_and_ignores_comments_and_remote_uris() {
        let paths = vec![
            PathBuf::from("/home/user/My Assets/图标 01.png"), // lang-ok: CJK UTF-8 test fixture
            PathBuf::from("/tmp/plain_file.txt"),
        ];
        let encoded = encode_uri_list(&paths);
        assert!(encoded.contains("file:///home/user/My%20Assets/"));
        assert!(encoded.ends_with("\r\n"));

        let with_noise =
            format!("# comment line\r\n{encoded}\r\nhttps://example.com/ignored.png\r\n   \r\n");
        let decoded = decode_uri_list(&with_noise);
        assert_eq!(decoded, paths);
    }

    #[test]
    fn tab_tear_payload_encodes_and_decodes_losslessly() {
        let payload = TabTearPayload {
            source_window_id: 1,
            tab_id: 42,
            title: "文档\t预览".to_string(), // lang-ok: CJK UTF-8 test fixture
        };
        let wire = payload.encode();
        assert_eq!(TabTearPayload::decode(&wire), Some(payload));
        assert_eq!(TabTearPayload::decode("invalid"), None);
    }

    #[test]
    fn tab_tear_state_machine_covers_dock_spawn_and_cancel() {
        let mut state = TabTearDragState::default();
        let payload = TabTearPayload {
            source_window_id: 1,
            tab_id: 7,
            title: "Showcase".to_string(),
        };

        // 1. 拖入另一窗口并接受 -> DockIntoWindow
        state.start(payload.clone());
        state.enter_window(2, 120.0, 24.0);
        state.motion(180.0, 28.0);
        assert_eq!(
            state.finish_accepted(),
            Some(TabTearDropOutcome::DockIntoWindow {
                target_window_id: 2,
                local_x: 180.0,
                local_y: 28.0,
                payload: payload.clone(),
            })
        );
        assert!(!state.is_active());

        // 2. 拖出窗外释放 -> SpawnNewWindow
        state.start(payload.clone());
        state.enter_window(2, 50.0, 10.0);
        state.leave_window(2);
        assert_eq!(
            state.finish_unaccepted(Some((640, 360))),
            Some(TabTearDropOutcome::SpawnNewWindow {
                screen_pos: Some((640, 360)),
                payload: payload.clone(),
            })
        );

        // 3. Esc/右键取消 -> Cancelled
        state.start(payload);
        assert_eq!(state.cancel(), Some(TabTearDropOutcome::Cancelled));
        assert!(!state.is_active());
    }

    #[test]
    fn xdnd_source_negotiation_state_machine_handles_enter_position_status_drop_finished() {
        let mut xdnd = XdndSourceState::default();
        let ghost_xid = 777;
        xdnd.begin(100, vec![ghost_xid]);
        assert!(xdnd.is_active());

        // Excluded ghost window XID must be ignored.
        assert!(
            xdnd.on_pointer_motion(Some(ghost_xid), 5, 200, 300)
                .is_empty()
        );

        // Moving onto an XDND-aware target sends XdndEnter + XdndPosition.
        let actions = xdnd.on_pointer_motion(Some(200), 5, 400, 250);
        assert_eq!(
            actions,
            vec![
                XdndSourceAction::SendEnter {
                    target_window: 200,
                    xdnd_version: 5,
                },
                XdndSourceAction::SendPosition {
                    target_window: 200,
                    root_x: 400,
                    root_y: 250,
                },
            ]
        );

        // Moving to another target sends XdndLeave to old target, then XdndEnter + XdndPosition.
        let switch_actions = xdnd.on_pointer_motion(Some(300), 5, 600, 300);
        assert_eq!(
            switch_actions,
            vec![
                XdndSourceAction::SendLeave { target_window: 200 },
                XdndSourceAction::SendEnter {
                    target_window: 300,
                    xdnd_version: 5,
                },
                XdndSourceAction::SendPosition {
                    target_window: 300,
                    root_x: 600,
                    root_y: 300,
                },
            ]
        );

        // Target accepts copy action -> release sends XdndDrop -> XdndFinished completes.
        const ACTION_COPY: u32 = 1;
        const ACTION_MOVE: u32 = 2;
        xdnd.on_xdnd_status(300, true, ACTION_COPY);
        assert_eq!(
            xdnd.on_pointer_release(),
            vec![XdndSourceAction::SendDrop { target_window: 300 }]
        );
        assert_eq!(
            xdnd.on_xdnd_finished(300, true, ACTION_MOVE),
            Some(OutboundFileDragOutcome::Completed(
                crate::overlay_host::FileDragEffect::Copy
            ))
        );
        assert!(!xdnd.is_active());
    }

    #[test]
    fn wayland_drag_icon_bitmap_converts_rgba_to_premultiplied_argb8888_and_handles_empty_fallback()
    {
        let bmp = DragIconBitmap {
            width: 2,
            height: 1,
            hotspot: (4, 6),
            rgba8: vec![200, 100, 50, 255, 255, 0, 128, 0],
        };
        let argb = bmp.to_premultiplied_argb8888().expect("valid bitmap");
        // Pixel 0: opaque RGBA(200, 100, 50, 255) -> BGRA(50, 100, 200, 255)
        assert_eq!(&argb[0..4], &[50, 100, 200, 255]);
        // Pixel 1: transparent alpha=0 -> premultiplied BGRA(0, 0, 0, 0)
        assert_eq!(&argb[4..8], &[0, 0, 0, 0]);

        let invalid = DragIconBitmap {
            width: 0,
            height: 10,
            hotspot: (0, 0),
            rgba8: Vec::new(),
        };
        assert_eq!(invalid.to_premultiplied_argb8888(), None);
    }

    #[test]
    fn xdnd_source_guarded_blocks_protocol_until_drag_guard_allows() {
        let mut xdnd = XdndSourceState::default();
        xdnd.begin_guarded(10, vec![99]);
        assert!(!xdnd.is_outbound_guard_allowed());
        assert!(xdnd.on_pointer_motion(Some(20), 5, 100, 100).is_empty());

        xdnd.set_outbound_guard_allowed(true);
        let actions = xdnd.on_pointer_motion(Some(20), 5, 120, 140);
        assert!(actions.iter().any(|a| matches!(
            a,
            XdndSourceAction::SendEnter {
                target_window: 20,
                ..
            }
        )));
        let req = OutboundFileDragRequest::new(vec![PathBuf::from("/tmp/a.txt")]);
        assert_eq!(
            dispatch_linux_outbound_file_drag_guarded(&req, false).expect("guarded cancel"),
            OutboundFileDragOutcome::Cancelled
        );
    }
}
