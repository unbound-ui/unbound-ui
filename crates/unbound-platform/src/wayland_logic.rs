use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::win32_window::{CursorIcon, PhysicalPosition, PhysicalSize, ResizeDirection};
use crate::window::{ImeEvent, Modifiers, PlatformKey, ScreenRect};

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PrimaryOutputMetrics {
    pub physical_width: u32,
    pub physical_height: u32,
    pub scale_factor: f32,
    pub refresh_rate_hz: Option<f32>,
}

impl PrimaryOutputMetrics {
    #[must_use]
    pub fn logical_size(&self) -> (u32, u32) {
        let scale = if self.scale_factor.is_finite() && self.scale_factor > 0.0 {
            f64::from(self.scale_factor)
        } else {
            1.0
        };
        let w = (f64::from(self.physical_width) / scale).round().max(1.0) as u32;
        let h = (f64::from(self.physical_height) / scale).round().max(1.0) as u32;
        (w, h)
    }
}

static PRIMARY_OUTPUT: OnceLock<Mutex<Option<PrimaryOutputMetrics>>> = OnceLock::new();

pub fn set_primary_output_metrics(metrics: PrimaryOutputMetrics) {
    if metrics.physical_width == 0 || metrics.physical_height == 0 {
        return;
    }
    let lock = PRIMARY_OUTPUT.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = Some(metrics);
    }
}

#[must_use]
pub fn primary_output_metrics() -> Option<PrimaryOutputMetrics> {
    let lock = PRIMARY_OUTPUT.get_or_init(|| Mutex::new(None));
    lock.lock().ok().and_then(|guard| *guard)
}

pub trait WaylandClipboardBackend: Send + Sync {
    fn read_text(&self) -> Option<String>;
    fn write_text(&self, text: &str) -> bool;
    fn read_file_paths(&self) -> Option<Vec<std::path::PathBuf>> {
        None
    }
    fn read_file_drop_effect(&self) -> Option<crate::clipboard::ClipboardFileDropEffect> {
        None
    }
    fn read_files_with_effect(
        &self,
    ) -> Option<(
        Vec<std::path::PathBuf>,
        Option<crate::clipboard::ClipboardFileDropEffect>,
    )> {
        let paths = self.read_file_paths()?;
        let effect = if paths.is_empty() {
            None
        } else {
            self.read_file_drop_effect()
        };
        Some((paths, effect))
    }
    fn write_file_paths(
        &self,
        _paths: &[std::path::PathBuf],
        _effect: crate::clipboard::ClipboardFileDropEffect,
        _uri_list: &str,
        _gnome_copied_files: &str,
    ) -> bool {
        false
    }
    fn read_image_png(&self) -> Option<Vec<u8>> {
        None
    }
    fn write_image_png(&self, _png_bytes: &[u8]) -> bool {
        false
    }
}

static WAYLAND_CLIPBOARD: OnceLock<Mutex<Option<std::sync::Arc<dyn WaylandClipboardBackend>>>> =
    OnceLock::new();

pub fn register_wayland_clipboard(backend: Option<std::sync::Arc<dyn WaylandClipboardBackend>>) {
    let lock = WAYLAND_CLIPBOARD.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = backend;
    }
}

#[must_use]
pub fn read_wayland_clipboard_text() -> Option<String> {
    let lock = WAYLAND_CLIPBOARD.get_or_init(|| Mutex::new(None));
    let backend = lock.lock().ok()?.clone()?;
    backend.read_text()
}

#[must_use]
pub fn write_wayland_clipboard_text(text: &str) -> bool {
    let lock = WAYLAND_CLIPBOARD.get_or_init(|| Mutex::new(None));
    let Some(backend) = lock.lock().ok().and_then(|g| g.clone()) else {
        return false;
    };
    backend.write_text(text)
}

#[must_use]
pub fn read_wayland_clipboard_file_paths() -> Option<Vec<std::path::PathBuf>> {
    let lock = WAYLAND_CLIPBOARD.get_or_init(|| Mutex::new(None));
    let backend = lock.lock().ok()?.clone()?;
    backend.read_file_paths()
}

#[must_use]
pub fn read_wayland_clipboard_file_drop_effect() -> Option<crate::clipboard::ClipboardFileDropEffect>
{
    let lock = WAYLAND_CLIPBOARD.get_or_init(|| Mutex::new(None));
    let backend = lock.lock().ok()?.clone()?;
    backend.read_file_drop_effect()
}

#[must_use]
pub fn write_wayland_clipboard_file_paths(
    paths: &[std::path::PathBuf],
    effect: crate::clipboard::ClipboardFileDropEffect,
    uri_list: &str,
    gnome_copied_files: &str,
) -> bool {
    let lock = WAYLAND_CLIPBOARD.get_or_init(|| Mutex::new(None));
    let Some(backend) = lock.lock().ok().and_then(|g| g.clone()) else {
        return false;
    };
    backend.write_file_paths(paths, effect, uri_list, gnome_copied_files)
}

#[must_use]
pub fn read_wayland_clipboard_files_with_effect() -> Option<(
    Vec<std::path::PathBuf>,
    Option<crate::clipboard::ClipboardFileDropEffect>,
)> {
    let lock = WAYLAND_CLIPBOARD.get_or_init(|| Mutex::new(None));
    let backend = lock.lock().ok()?.clone()?;
    backend.read_files_with_effect()
}

#[must_use]
pub fn read_wayland_clipboard_image_png() -> Option<Vec<u8>> {
    let lock = WAYLAND_CLIPBOARD.get_or_init(|| Mutex::new(None));
    let backend = lock.lock().ok()?.clone()?;
    backend.read_image_png()
}

#[must_use]
pub fn write_wayland_clipboard_image_png(png_bytes: &[u8]) -> bool {
    let lock = WAYLAND_CLIPBOARD.get_or_init(|| Mutex::new(None));
    let Some(backend) = lock.lock().ok().and_then(|g| g.clone()) else {
        return false;
    };
    backend.write_image_png(png_bytes)
}

#[derive(Copy, Clone, Debug)]
pub struct WaylandFrameThrottle {
    hidden_or_minimized: bool,
    frame_callback_pending: bool,
    frame_callback_sent_at: Option<Instant>,
    suspend_threshold: Duration,
}

impl Default for WaylandFrameThrottle {
    fn default() -> Self {
        Self::new(Duration::from_millis(250))
    }
}

impl WaylandFrameThrottle {
    #[must_use]
    pub const fn new(suspend_threshold: Duration) -> Self {
        Self {
            hidden_or_minimized: false,
            frame_callback_pending: false,
            frame_callback_sent_at: None,
            suspend_threshold,
        }
    }

    pub fn set_hidden_or_minimized(&mut self, hidden: bool) {
        self.hidden_or_minimized = hidden;
        if !hidden {
            self.frame_callback_pending = false;
            self.frame_callback_sent_at = None;
        }
    }

    pub fn on_frame_requested(&mut self, now: Instant) {
        if !self.frame_callback_pending {
            self.frame_callback_pending = true;
            self.frame_callback_sent_at = Some(now);
        }
    }

    pub fn on_frame_done(&mut self) {
        self.frame_callback_pending = false;
        self.frame_callback_sent_at = None;
    }

    #[must_use]
    pub fn is_suspended(&self, now: Instant) -> bool {
        if self.hidden_or_minimized {
            return true;
        }
        if self.frame_callback_pending {
            if let Some(sent_at) = self.frame_callback_sent_at {
                return now.saturating_duration_since(sent_at) >= self.suspend_threshold;
            }
        }
        false
    }
}

#[must_use]
pub fn translate_evdev_key(keycode: u32, modifiers: Modifiers) -> (PlatformKey, Option<String>) {
    let suppress_text = modifiers.control || modifiers.alt || modifiers.meta;
    let shift = modifiers.shift;

    match keycode {
        1 => (PlatformKey::Named("Escape".into()), None),
        14 => (PlatformKey::Named("Backspace".into()), None),
        15 => (PlatformKey::Named("Tab".into()), None),
        28 | 96 => (PlatformKey::Named("Enter".into()), None),
        57 => (
            PlatformKey::Named("Space".into()),
            (!suppress_text).then(|| " ".to_owned()),
        ),
        58 => (PlatformKey::Named("CapsLock".into()), None),
        59..=68 => (PlatformKey::Named(format!("F{}", keycode - 58)), None),
        87 => (PlatformKey::Named("F11".into()), None),
        88 => (PlatformKey::Named("F12".into()), None),
        102 => (PlatformKey::Named("Home".into()), None),
        103 => (PlatformKey::Named("ArrowUp".into()), None),
        104 => (PlatformKey::Named("PageUp".into()), None),
        105 => (PlatformKey::Named("ArrowLeft".into()), None),
        106 => (PlatformKey::Named("ArrowRight".into()), None),
        107 => (PlatformKey::Named("End".into()), None),
        108 => (PlatformKey::Named("ArrowDown".into()), None),
        109 => (PlatformKey::Named("PageDown".into()), None),
        110 => (PlatformKey::Named("Insert".into()), None),
        111 => (PlatformKey::Named("Delete".into()), None),
        127 | 139 => (PlatformKey::Named("ContextMenu".into()), None),
        _ => {
            if let Some((normal, shifted)) = evdev_printable_pair(keycode) {
                let ch = if shift { shifted } else { normal };
                let s = ch.to_string();
                let text = (!suppress_text).then(|| s.clone());
                (PlatformKey::Character(s), text)
            } else {
                (PlatformKey::Other(keycode), None)
            }
        }
    }
}

const fn evdev_printable_pair(keycode: u32) -> Option<(char, char)> {
    match keycode {
        2 => Some(('1', '!')),
        3 => Some(('2', '@')),
        4 => Some(('3', '#')),
        5 => Some(('4', '$')),
        6 => Some(('5', '%')),
        7 => Some(('6', '^')),
        8 => Some(('7', '&')),
        9 => Some(('8', '*')),
        10 => Some(('9', '(')),
        11 => Some(('0', ')')),
        12 => Some(('-', '_')),
        13 => Some(('=', '+')),
        16 => Some(('q', 'Q')),
        17 => Some(('w', 'W')),
        18 => Some(('e', 'E')),
        19 => Some(('r', 'R')),
        20 => Some(('t', 'T')),
        21 => Some(('y', 'Y')),
        22 => Some(('u', 'U')),
        23 => Some(('i', 'I')),
        24 => Some(('o', 'O')),
        25 => Some(('p', 'P')),
        26 => Some(('[', '{')),
        27 => Some((']', '}')),
        30 => Some(('a', 'A')),
        31 => Some(('s', 'S')),
        32 => Some(('d', 'D')),
        33 => Some(('f', 'F')),
        34 => Some(('g', 'G')),
        35 => Some(('h', 'H')),
        36 => Some(('j', 'J')),
        37 => Some(('k', 'K')),
        38 => Some(('l', 'L')),
        39 => Some((';', ':')),
        40 => Some(('\'', '"')),
        41 => Some(('`', '~')),
        43 => Some(('\\', '|')),
        44 => Some(('z', 'Z')),
        45 => Some(('x', 'X')),
        46 => Some(('c', 'C')),
        47 => Some(('v', 'V')),
        48 => Some(('b', 'B')),
        49 => Some(('n', 'N')),
        50 => Some(('m', 'M')),
        51 => Some((',', '<')),
        52 => Some(('.', '>')),
        53 => Some(('/', '?')),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct KeyRepeatState {
    pub rate_hz: i32,
    pub delay_ms: i32,
    held: Option<(u32, PlatformKey, Option<String>)>,
    next_fire: Option<Instant>,
}

impl Default for KeyRepeatState {
    fn default() -> Self {
        Self {
            rate_hz: 25,
            delay_ms: 400,
            held: None,
            next_fire: None,
        }
    }
}

impl KeyRepeatState {
    pub fn set_repeat_info(&mut self, rate_hz: i32, delay_ms: i32) {
        self.rate_hz = rate_hz.max(0);
        self.delay_ms = delay_ms.max(0);
        if self.rate_hz == 0 {
            self.next_fire = None;
        }
    }

    pub fn on_key_down(
        &mut self,
        keycode: u32,
        key: PlatformKey,
        text: Option<String>,
        now: Instant,
    ) {
        self.held = Some((keycode, key, text));
        if self.rate_hz > 0 {
            self.next_fire = Some(now + Duration::from_millis(self.delay_ms as u64));
        } else {
            self.next_fire = None;
        }
    }

    pub fn on_key_up(&mut self, keycode: u32) {
        if self
            .held
            .as_ref()
            .is_some_and(|(code, _, _)| *code == keycode)
        {
            self.held = None;
            self.next_fire = None;
        }
    }

    pub fn clear(&mut self) {
        self.held = None;
        self.next_fire = None;
    }

    #[must_use]
    pub const fn next_wake(&self) -> Option<Instant> {
        self.next_fire
    }

    pub fn poll_repeat(&mut self, now: Instant) -> Option<(PlatformKey, Option<String>)> {
        let fire_at = self.next_fire?;
        if now < fire_at || self.rate_hz <= 0 {
            return None;
        }
        let (_, key, text) = self.held.clone()?;
        let period = Duration::from_nanos(1_000_000_000 / (self.rate_hz as u64).max(1));
        self.next_fire = Some(now + period);
        Some((key, text))
    }
}

#[must_use]
pub const fn wayland_cursor_name(icon: CursorIcon) -> &'static str {
    match icon {
        CursorIcon::Default | CursorIcon::Custom(_) => "default",
        CursorIcon::Pointer => "pointer",
        CursorIcon::Text => "text",
        CursorIcon::Grab => "grab",
        CursorIcon::Grabbing => "grabbing",
        CursorIcon::Crosshair => "crosshair",
        CursorIcon::Move => "move",
        CursorIcon::NsResize => "ns-resize",
        CursorIcon::EwResize => "ew-resize",
        CursorIcon::NwseResize => "nwse-resize",
        CursorIcon::NeswResize => "nesw-resize",
        CursorIcon::NotAllowed => "not-allowed",
        CursorIcon::Hidden => "none",
    }
}

#[must_use]
pub const fn cursor_for_resize_direction(direction: ResizeDirection) -> CursorIcon {
    match direction {
        ResizeDirection::North | ResizeDirection::South => CursorIcon::NsResize,
        ResizeDirection::West | ResizeDirection::East => CursorIcon::EwResize,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::NwseResize,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::NeswResize,
    }
}

#[must_use]
pub fn csd_resize_direction_at(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    border: f64,
) -> Option<ResizeDirection> {
    if width <= 0.0 || height <= 0.0 || border <= 0.0 {
        return None;
    }
    let left = x >= 0.0 && x < border;
    let right = x <= width && x > width - border;
    let top = y >= 0.0 && y < border;
    let bottom = y <= height && y > height - border;
    match (top, bottom, left, right) {
        (true, _, true, _) => Some(ResizeDirection::NorthWest),
        (true, _, _, true) => Some(ResizeDirection::NorthEast),
        (_, true, true, _) => Some(ResizeDirection::SouthWest),
        (_, true, _, true) => Some(ResizeDirection::SouthEast),
        (true, _, _, _) => Some(ResizeDirection::North),
        (_, true, _, _) => Some(ResizeDirection::South),
        (_, _, true, _) => Some(ResizeDirection::West),
        (_, _, _, true) => Some(ResizeDirection::East),
        _ => None,
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct WaylandPopupPlacement {
    pub width: i32,
    pub height: i32,
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub anchor_width: i32,
    pub anchor_height: i32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub slide_x: bool,
    pub slide_y: bool,
    pub resize: bool,
}

#[must_use]
pub fn compute_wayland_popup_placement(
    anchor_rect: Option<ScreenRect>,
    popup_rect: ScreenRect,
    scale_factor: f64,
) -> WaylandPopupPlacement {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let to_logical = |v: i32| ((f64::from(v)) / scale).round() as i32;
    let to_logical_u = |v: u32| ((f64::from(v)) / scale).round().max(1.0) as i32;

    let width = to_logical_u(popup_rect.width);
    let height = to_logical_u(popup_rect.height);

    if let Some(anchor) = anchor_rect {
        WaylandPopupPlacement {
            width,
            height,
            anchor_x: to_logical(anchor.x),
            anchor_y: to_logical(anchor.y),
            anchor_width: to_logical_u(anchor.width),
            anchor_height: to_logical_u(anchor.height),
            offset_x: 0,
            offset_y: 0,
            flip_x: true,
            flip_y: true,
            slide_x: true,
            slide_y: true,
            resize: true,
        }
    } else {
        WaylandPopupPlacement {
            width,
            height,
            anchor_x: to_logical(popup_rect.x),
            anchor_y: to_logical(popup_rect.y),
            anchor_width: 1,
            anchor_height: 1,
            offset_x: 0,
            offset_y: 0,
            flip_x: true,
            flip_y: true,
            slide_x: true,
            slide_y: true,
            resize: true,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct WaylandImeCursorRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[must_use]
pub fn compute_wayland_ime_cursor_rect(
    position: PhysicalPosition,
    size: PhysicalSize,
    scale_factor: f64,
    window_size: PhysicalSize,
) -> WaylandImeCursorRect {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let win_w = (f64::from(window_size.width.max(1)) / scale)
        .round()
        .max(1.0) as i32;
    let win_h = (f64::from(window_size.height.max(1)) / scale)
        .round()
        .max(1.0) as i32;

    let raw_x = (f64::from(position.x) / scale).round() as i32;
    let raw_y = (f64::from(position.y) / scale).round() as i32;
    let raw_w = (f64::from(size.width) / scale).round().max(1.0) as i32;
    let raw_h = (f64::from(size.height) / scale).round().max(1.0) as i32;

    let x = raw_x.clamp(0, win_w.saturating_sub(1));
    let y = raw_y.clamp(0, win_h.saturating_sub(1));
    let max_w = (win_w - x).max(1);
    let max_h = (win_h - y).max(1);
    let width = raw_w.clamp(1, max_w);
    let height = raw_h.clamp(1, max_h);

    WaylandImeCursorRect {
        x,
        y,
        width,
        height,
    }
}

fn clamp_utf8_boundary(text: &str, idx: usize) -> usize {
    let mut pos = idx.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WaylandImeProtocolAction {
    None,
    Enable {
        cursor_rect: Option<WaylandImeCursorRect>,
    },
    UpdateCursorRect(WaylandImeCursorRect),
    Disable,
}

#[derive(Clone, Debug, Default)]
pub struct WaylandImeState {
    focused_surface: Option<u32>,
    ime_allowed: bool,
    enabled_on_compositor: bool,
    active_composition: bool,
    pending_preedit: Option<(String, Option<(usize, usize)>)>,
    pending_commit: Option<String>,
    last_cursor_rect: Option<WaylandImeCursorRect>,
}

impl WaylandImeState {
    #[must_use]
    pub const fn focused_surface(&self) -> Option<u32> {
        self.focused_surface
    }

    #[must_use]
    pub const fn has_active_composition(&self) -> bool {
        self.active_composition
    }

    pub fn on_enter(&mut self, surface_id: u32) -> WaylandImeProtocolAction {
        self.focused_surface = Some(surface_id);
        self.pending_preedit = None;
        self.pending_commit = None;
        if self.ime_allowed && !self.enabled_on_compositor {
            self.enabled_on_compositor = true;
            WaylandImeProtocolAction::Enable {
                cursor_rect: self.last_cursor_rect,
            }
        } else {
            WaylandImeProtocolAction::None
        }
    }

    pub fn on_leave(&mut self, surface_id: u32) -> (WaylandImeProtocolAction, Option<ImeEvent>) {
        if self.focused_surface == Some(surface_id) {
            self.focused_surface = None;
        }
        self.cancel_and_disable()
    }

    pub fn on_focus_lost(&mut self) -> (WaylandImeProtocolAction, Option<ImeEvent>) {
        self.cancel_and_disable()
    }

    pub fn set_allowed(&mut self, allowed: bool) -> (WaylandImeProtocolAction, Option<ImeEvent>) {
        self.ime_allowed = allowed;
        if allowed {
            if self.focused_surface.is_some() && !self.enabled_on_compositor {
                self.enabled_on_compositor = true;
                return (
                    WaylandImeProtocolAction::Enable {
                        cursor_rect: self.last_cursor_rect,
                    },
                    None,
                );
            }
            (WaylandImeProtocolAction::None, None)
        } else {
            self.cancel_and_disable()
        }
    }

    pub fn set_cursor_area(&mut self, rect: WaylandImeCursorRect) -> WaylandImeProtocolAction {
        if self.last_cursor_rect == Some(rect) {
            return WaylandImeProtocolAction::None;
        }
        self.last_cursor_rect = Some(rect);
        if self.enabled_on_compositor {
            WaylandImeProtocolAction::UpdateCursorRect(rect)
        } else {
            WaylandImeProtocolAction::None
        }
    }

    pub fn on_preedit(&mut self, text: Option<String>, cursor_begin: i32, cursor_end: i32) {
        let text = text.unwrap_or_default();
        let selection = if cursor_begin >= 0 && cursor_end >= 0 {
            let start = clamp_utf8_boundary(&text, cursor_begin as usize);
            let end = clamp_utf8_boundary(&text, cursor_end as usize);
            Some((start.min(end), start.max(end)))
        } else {
            None
        };
        self.pending_preedit = Some((text, selection));
    }

    pub fn on_commit(&mut self, text: Option<String>) {
        self.pending_commit = text.filter(|s| !s.is_empty());
    }

    pub fn on_done(&mut self) -> Vec<ImeEvent> {
        let commit = self.pending_commit.take();
        let preedit = self.pending_preedit.take();
        let mut out = Vec::new();

        if let Some(text) = commit {
            self.active_composition = false;
            out.push(ImeEvent::Commit(text));
        }

        match preedit {
            Some((text, sel)) if !text.is_empty() => {
                self.active_composition = true;
                out.push(ImeEvent::Preedit(text, sel));
            }
            Some(_) => {
                if self.active_composition {
                    self.active_composition = false;
                    out.push(ImeEvent::Preedit(String::new(), None));
                }
            }
            None => {
                if self.active_composition {
                    self.active_composition = false;
                    out.push(ImeEvent::Preedit(String::new(), None));
                }
            }
        }

        out
    }

    fn cancel_and_disable(&mut self) -> (WaylandImeProtocolAction, Option<ImeEvent>) {
        self.pending_preedit = None;
        self.pending_commit = None;
        let action = if self.enabled_on_compositor {
            self.enabled_on_compositor = false;
            WaylandImeProtocolAction::Disable
        } else {
            WaylandImeProtocolAction::None
        };
        let event = if self.active_composition {
            self.active_composition = false;
            Some(ImeEvent::Disabled)
        } else {
            None
        };
        (action, event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evdev_key_translation_covers_navigation_letters_and_modifiers() {
        let none = Modifiers::default();
        assert_eq!(
            translate_evdev_key(1, none),
            (PlatformKey::Named("Escape".into()), None)
        );
        assert_eq!(
            translate_evdev_key(15, none),
            (PlatformKey::Named("Tab".into()), None)
        );
        assert_eq!(
            translate_evdev_key(30, none),
            (PlatformKey::Character("a".into()), Some("a".into()))
        );
        let shifted = Modifiers {
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            translate_evdev_key(30, shifted),
            (PlatformKey::Character("A".into()), Some("A".into()))
        );
        let ctrl = Modifiers {
            control: true,
            ..Default::default()
        };
        assert_eq!(
            translate_evdev_key(46, ctrl),
            (PlatformKey::Character("c".into()), None)
        );
    }

    #[test]
    fn wayland_frame_throttle_suspends_on_hidden_or_stalled_frame_callback() {
        let mut throttle = WaylandFrameThrottle::new(Duration::from_millis(200));
        let t0 = Instant::now();
        assert!(!throttle.is_suspended(t0));

        throttle.on_frame_requested(t0);
        assert!(!throttle.is_suspended(t0 + Duration::from_millis(100)));
        assert!(throttle.is_suspended(t0 + Duration::from_millis(250)));

        throttle.on_frame_done();
        assert!(!throttle.is_suspended(t0 + Duration::from_millis(300)));

        throttle.set_hidden_or_minimized(true);
        assert!(throttle.is_suspended(t0 + Duration::from_millis(300)));
        throttle.set_hidden_or_minimized(false);
        assert!(!throttle.is_suspended(t0 + Duration::from_millis(300)));
    }

    #[test]
    fn key_repeat_state_fires_after_delay_and_stops_on_release() {
        let mut repeat = KeyRepeatState::default();
        repeat.set_repeat_info(20, 300);
        let t0 = Instant::now();
        repeat.on_key_down(30, PlatformKey::Character("a".into()), Some("a".into()), t0);
        assert!(
            repeat
                .poll_repeat(t0 + Duration::from_millis(200))
                .is_none()
        );
        assert_eq!(
            repeat.poll_repeat(t0 + Duration::from_millis(300)),
            Some((PlatformKey::Character("a".into()), Some("a".into())))
        );
        repeat.on_key_up(30);
        assert!(
            repeat
                .poll_repeat(t0 + Duration::from_millis(500))
                .is_none()
        );
    }

    #[test]
    fn csd_resize_hit_test_detects_all_edges_and_corners() {
        assert_eq!(
            csd_resize_direction_at(2.0, 2.0, 800.0, 600.0, 6.0),
            Some(ResizeDirection::NorthWest)
        );
        assert_eq!(
            csd_resize_direction_at(798.0, 598.0, 800.0, 600.0, 6.0),
            Some(ResizeDirection::SouthEast)
        );
        assert_eq!(
            csd_resize_direction_at(400.0, 2.0, 800.0, 600.0, 6.0),
            Some(ResizeDirection::North)
        );
        assert_eq!(
            csd_resize_direction_at(400.0, 300.0, 800.0, 600.0, 6.0),
            None
        );
    }

    #[test]
    fn wayland_popup_placement_converts_relative_anchor_and_enables_flip_slide_resize() {
        let anchor = ScreenRect::new(200, 100, 160, 64);
        let popup = ScreenRect::new(200, 164, 320, 240);
        let placed = compute_wayland_popup_placement(Some(anchor), popup, 2.0);
        assert_eq!(placed.anchor_x, 100);
        assert_eq!(placed.anchor_y, 50);
        assert_eq!(placed.anchor_width, 80);
        assert_eq!(placed.anchor_height, 32);
        assert_eq!(placed.width, 160);
        assert_eq!(placed.height, 120);
        assert!(
            placed.flip_x && placed.flip_y && placed.slide_x && placed.slide_y && placed.resize
        );
    }

    #[test]
    fn cursor_names_map_every_standard_icon() {
        assert_eq!(wayland_cursor_name(CursorIcon::Default), "default");
        assert_eq!(wayland_cursor_name(CursorIcon::Pointer), "pointer");
        assert_eq!(wayland_cursor_name(CursorIcon::Text), "text");
        assert_eq!(wayland_cursor_name(CursorIcon::NwseResize), "nwse-resize");
        assert_eq!(
            cursor_for_resize_direction(ResizeDirection::East),
            CursorIcon::EwResize
        );
    }

    #[test]
    fn wayland_ime_cursor_rect_scales_clamps_and_deduplicates() {
        let rect = compute_wayland_ime_cursor_rect(
            PhysicalPosition::new(300, 150),
            PhysicalSize::new(3, 36),
            1.5,
            PhysicalSize::new(1200, 900),
        );
        assert_eq!(
            rect,
            WaylandImeCursorRect {
                x: 200,
                y: 100,
                width: 2,
                height: 24,
            }
        );

        let clamped = compute_wayland_ime_cursor_rect(
            PhysicalPosition::new(-40, 2000),
            PhysicalSize::new(0, 0),
            2.0,
            PhysicalSize::new(800, 600),
        );
        assert_eq!(
            clamped,
            WaylandImeCursorRect {
                x: 0,
                y: 299,
                width: 1,
                height: 1,
            }
        );

        let mut ime = WaylandImeState::default();
        assert_eq!(ime.on_enter(7), WaylandImeProtocolAction::None);
        assert_eq!(
            ime.set_allowed(true),
            (WaylandImeProtocolAction::Enable { cursor_rect: None }, None)
        );
        assert_eq!(
            ime.set_cursor_area(rect),
            WaylandImeProtocolAction::UpdateCursorRect(rect)
        );
        assert_eq!(ime.set_cursor_area(rect), WaylandImeProtocolAction::None);
    }

    #[test]
    fn wayland_ime_double_buffer_flushes_atomically_on_done_without_caching_commits() {
        let mut ime = WaylandImeState::default();
        ime.on_enter(1);
        let _ = ime.set_allowed(true);

        let long_cjk = "中文输入法超长预编辑测试内容校验组合区间".to_string(); // lang-ok: CJK UTF-8 test fixture
        ime.on_preedit(Some(long_cjk.clone()), 0, long_cjk.len() as i32);
        assert!(!ime.has_active_composition());
        let events = ime.on_done();
        assert_eq!(
            events,
            vec![ImeEvent::Preedit(
                long_cjk.clone(),
                Some((0, long_cjk.len()))
            )]
        );
        assert!(ime.has_active_composition());

        ime.on_commit(Some("你好世界".to_string())); // lang-ok: CJK UTF-8 test fixture
        let events = ime.on_done();
        assert_eq!(events, vec![ImeEvent::Commit("你好世界".to_string())]); // lang-ok: CJK UTF-8 test fixture
        assert!(!ime.has_active_composition());

        assert!(ime.on_done().is_empty());
    }

    #[test]
    fn wayland_ime_cancels_active_composition_on_leave_focus_loss_or_disable() {
        let mut ime = WaylandImeState::default();
        ime.on_enter(9);
        let _ = ime.set_allowed(true);
        ime.on_preedit(Some("zhongwen".to_string()), 8, 8);
        let _ = ime.on_done();
        assert!(ime.has_active_composition());

        let (action, ev) = ime.on_leave(9);
        assert_eq!(action, WaylandImeProtocolAction::Disable);
        assert_eq!(ev, Some(ImeEvent::Disabled));
        assert!(!ime.has_active_composition());

        assert_eq!(
            ime.on_enter(9),
            WaylandImeProtocolAction::Enable { cursor_rect: None }
        );
        ime.on_preedit(Some("nihao".to_string()), 5, 5);
        let _ = ime.on_done();
        let (action, ev) = ime.set_allowed(false);
        assert_eq!(action, WaylandImeProtocolAction::Disable);
        assert_eq!(ev, Some(ImeEvent::Disabled));
        assert!(!ime.has_active_composition());
    }
}
