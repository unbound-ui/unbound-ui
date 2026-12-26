use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use crate::ole_drag::{OutboundFileDragOutcome, OutboundFileDragRequest};
use crate::portal_logic::decode_file_uri;
use crate::window::PlatformError;

pub const URI_LIST_MIME: &str = "text/uri-list";

pub const UNBOUND_TAB_TEAR_MIME: &str = "application/x-unbound-tab-tearout";

const MAX_URI_LIST_ENTRIES: usize = 65_536;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabTearPayload {
    pub source_window_id: u64,
    pub tab_id: u64,
    pub title: String,
}

impl TabTearPayload {
    #[must_use]
    pub fn encode(&self) -> String {
        format!("{}\t{}\t{}", self.source_window_id, self.tab_id, self.title)
    }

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

#[derive(Clone, Debug, PartialEq)]
pub enum TabTearDropOutcome {
    DockIntoWindow {
        target_window_id: u64,
        local_x: f64,
        local_y: f64,
        payload: TabTearPayload,
    },
    SpawnNewWindow {
        screen_pos: Option<(i32, i32)>,
        payload: TabTearPayload,
    },
    Cancelled,
}

#[derive(Clone, Debug, Default)]
pub struct TabTearDragState {
    active: Option<TabTearPayload>,
    hovered_target: Option<(u64, f64, f64)>,
}

impl TabTearDragState {
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub fn start(&mut self, payload: TabTearPayload) {
        self.active = Some(payload);
        self.hovered_target = None;
    }

    pub fn enter_window(&mut self, target_window_id: u64, local_x: f64, local_y: f64) {
        if self.active.is_some() {
            self.hovered_target = Some((target_window_id, local_x, local_y));
        }
    }

    pub fn motion(&mut self, local_x: f64, local_y: f64) {
        if let Some((_, x, y)) = &mut self.hovered_target {
            *x = local_x;
            *y = local_y;
        }
    }

    pub fn leave_window(&mut self, window_id: u64) {
        if self
            .hovered_target
            .is_some_and(|(id, _, _)| id == window_id)
        {
            self.hovered_target = None;
        }
    }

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

    pub fn cancel(&mut self) -> Option<TabTearDropOutcome> {
        self.active.take()?;
        self.hovered_target = None;
        Some(TabTearDropOutcome::Cancelled)
    }
}

pub trait LinuxOutboundDragBackend: Send + Sync {
    fn begin_file_drag(
        &self,
        request: &OutboundFileDragRequest,
    ) -> Result<OutboundFileDragOutcome, PlatformError>;
}

static LINUX_OUTBOUND_DRAG: OnceLock<Mutex<Option<Arc<dyn LinuxOutboundDragBackend>>>> =
    OnceLock::new();

pub fn register_linux_outbound_drag(backend: Option<Arc<dyn LinuxOutboundDragBackend>>) {
    let lock = LINUX_OUTBOUND_DRAG.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = backend;
    }
}

pub fn dispatch_linux_outbound_file_drag(
    request: &OutboundFileDragRequest,
) -> Result<OutboundFileDragOutcome, PlatformError> {
    let lock = LINUX_OUTBOUND_DRAG.get_or_init(|| Mutex::new(None));
    let Some(backend) = lock.lock().ok().and_then(|g| g.clone()) else {
        return Ok(OutboundFileDragOutcome::Unsupported);
    };
    backend.begin_file_drag(request)
}

pub fn dispatch_linux_outbound_file_drag_guarded(
    request: &OutboundFileDragRequest,
    guard_allows_outbound: bool,
) -> Result<OutboundFileDragOutcome, PlatformError> {
    if !guard_allows_outbound {
        return Ok(OutboundFileDragOutcome::Cancelled);
    }
    dispatch_linux_outbound_file_drag(request)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DragIconBitmap {
    pub width: u32,
    pub height: u32,
    pub hotspot: (i32, i32),
    pub rgba8: Vec<u8>,
}

impl DragIconBitmap {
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

pub fn set_active_drag_icon_bitmap(icon: Option<DragIconBitmap>) {
    let lock = ACTIVE_DRAG_ICON.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = icon;
    }
}

#[must_use]
pub fn active_drag_icon_bitmap() -> Option<DragIconBitmap> {
    let lock = ACTIVE_DRAG_ICON.get_or_init(|| Mutex::new(None));
    lock.lock().ok().and_then(|g| g.clone())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XdndSourceAction {
    SendEnter {
        target_window: u32,
        xdnd_version: u8,
    },
    SendPosition {
        target_window: u32,
        root_x: i16,
        root_y: i16,
    },
    SendLeave {
        target_window: u32,
    },
    SendDrop {
        target_window: u32,
    },
    Finish(OutboundFileDragOutcome),
}

#[derive(Clone, Debug, Default)]
pub struct XdndSourceState {
    active: bool,
    source_window: u32,
    current_target: Option<u32>,
    target_version: u8,
    accepted_by_target: bool,
    accepted_action_atom: u32,
    awaiting_finished: bool,
    outbound_guard_allowed: bool,
    excluded_windows: Vec<u32>,
}

impl XdndSourceState {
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

    pub fn begin_guarded(&mut self, source_window: u32, excluded_windows: Vec<u32>) {
        self.begin(source_window, excluded_windows);
        self.outbound_guard_allowed = false;
    }

    pub fn set_outbound_guard_allowed(&mut self, allowed: bool) {
        self.outbound_guard_allowed = allowed;
    }

    #[must_use]
    pub const fn is_outbound_guard_allowed(&self) -> bool {
        self.outbound_guard_allowed
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    #[must_use]
    pub const fn current_target(&self) -> Option<u32> {
        self.current_target
    }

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

    pub fn on_xdnd_status(&mut self, target_window: u32, accepted: bool, action_atom: u32) {
        if self.active && self.current_target == Some(target_window) {
            self.accepted_by_target = accepted;
            self.accepted_action_atom = if accepted { action_atom } else { 0 };
        }
    }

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

        assert!(
            xdnd.on_pointer_motion(Some(ghost_xid), 5, 200, 300)
                .is_empty()
        );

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
        assert_eq!(&argb[0..4], &[50, 100, 200, 255]);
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
