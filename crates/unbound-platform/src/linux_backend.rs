use std::sync::{Mutex, OnceLock};

use crate::popup_host::clamp_popup_to_work_area;
use crate::win32_window::ResizeDirection;
use crate::window::{PlatformError, ScreenRect};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum LinuxBackendPreference {
    #[default]
    Auto,
    Wayland,
    X11,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LinuxBackendKind {
    Wayland,
    X11,
}

impl LinuxBackendKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wayland => "wayland",
            Self::X11 => "x11",
        }
    }

    #[must_use]
    pub const fn supports_global_window_positioning(self) -> bool {
        match self {
            Self::X11 => true,
            Self::Wayland => false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinuxDisplayEnv {
    pub wayland_display: Option<String>,
    pub wayland_socket: Option<String>,
    pub x11_display: Option<String>,
}

impl LinuxDisplayEnv {
    #[must_use]
    pub fn from_process() -> Self {
        Self {
            wayland_display: std::env::var("WAYLAND_DISPLAY").ok(),
            wayland_socket: std::env::var("WAYLAND_SOCKET").ok(),
            x11_display: std::env::var("DISPLAY").ok(),
        }
    }

    fn has_wayland(&self) -> bool {
        self.wayland_display
            .as_deref()
            .is_some_and(|v| !v.trim().is_empty())
            || self
                .wayland_socket
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
    }

    fn has_x11(&self) -> bool {
        self.x11_display
            .as_deref()
            .is_some_and(|v| !v.trim().is_empty())
    }
}

pub fn parse_linux_backend_env(raw: Option<&str>) -> Result<LinuxBackendPreference, PlatformError> {
    let Some(value) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(LinuxBackendPreference::Auto);
    };
    match value.to_ascii_lowercase().as_str() {
        "auto" => Ok(LinuxBackendPreference::Auto),
        "wayland" => Ok(LinuxBackendPreference::Wayland),
        "x11" => Ok(LinuxBackendPreference::X11),
        other => Err(PlatformError::EventLoop(format!(
            "invalid UNBOUND_LINUX_BACKEND='{other}'; expected one of: auto, wayland, x11"
        ))),
    }
}

pub fn select_linux_backend_order(
    pref: LinuxBackendPreference,
    env: &LinuxDisplayEnv,
) -> Result<Vec<LinuxBackendKind>, PlatformError> {
    match pref {
        LinuxBackendPreference::Wayland => Ok(vec![LinuxBackendKind::Wayland]),
        LinuxBackendPreference::X11 => Ok(vec![LinuxBackendKind::X11]),
        LinuxBackendPreference::Auto => {
            let mut order = Vec::with_capacity(2);
            if env.has_wayland() {
                order.push(LinuxBackendKind::Wayland);
            }
            if env.has_x11() {
                order.push(LinuxBackendKind::X11);
            }
            if order.is_empty() {
                return Err(PlatformError::EventLoop(
                    "no Linux display server detected (neither WAYLAND_DISPLAY/WAYLAND_SOCKET nor DISPLAY is set)".to_string(),
                ));
            }
            Ok(order)
        }
    }
}

static ACTIVE_LINUX_BACKEND: OnceLock<Mutex<Option<LinuxBackendKind>>> = OnceLock::new();

pub fn set_active_linux_backend(kind: Option<LinuxBackendKind>) {
    let lock = ACTIVE_LINUX_BACKEND.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = kind;
    }
}

#[must_use]
pub fn active_linux_backend() -> Option<LinuxBackendKind> {
    let lock = ACTIVE_LINUX_BACKEND.get_or_init(|| Mutex::new(None));
    lock.lock().ok().and_then(|guard| *guard)
}

#[must_use]
pub fn place_x11_popup_in_work_area(
    anchor_rect: Option<ScreenRect>,
    desired: ScreenRect,
    work_area: ScreenRect,
) -> ScreenRect {
    let mut rect = desired;
    if let Some(anchor) = anchor_rect {
        let work_left = i64::from(work_area.x);
        let work_top = i64::from(work_area.y);
        let work_right = work_left + i64::from(work_area.width);
        let work_bottom = work_top + i64::from(work_area.height);

        let desired_bottom = i64::from(rect.y) + i64::from(rect.height);
        if desired_bottom > work_bottom {
            let space_above = i64::from(anchor.y) - work_top;
            let space_below = work_bottom - (i64::from(anchor.y) + i64::from(anchor.height));
            if space_above > space_below {
                let flipped_y = i64::from(anchor.y) - i64::from(rect.height);
                rect.y = flipped_y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            }
        }

        let desired_right = i64::from(rect.x) + i64::from(rect.width);
        if desired_right > work_right {
            let space_left = i64::from(anchor.x) - work_left;
            let space_right = work_right - (i64::from(anchor.x) + i64::from(anchor.width));
            if space_left > space_right {
                let flipped_x = i64::from(anchor.x) - i64::from(rect.width);
                rect.x = flipped_x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            }
        }
    }
    clamp_popup_to_work_area(rect, work_area)
}

pub const X11_WM_SIZE_HINT_P_MIN_SIZE: u32 = 1 << 4;

pub const X11_WM_SIZE_HINT_P_MAX_SIZE: u32 = 1 << 5;

#[must_use]
pub fn encode_x11_wm_normal_hints(
    min_width: u32,
    min_height: u32,
    max_width: Option<u32>,
    max_height: Option<u32>,
    scale_factor: f64,
) -> [u32; 18] {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let mut hints = [0u32; 18];
    let mut flags = 0u32;

    let mut phys_min_w = 0u32;
    let mut phys_min_h = 0u32;
    if min_width > 0 || min_height > 0 {
        flags |= X11_WM_SIZE_HINT_P_MIN_SIZE;
        phys_min_w = if min_width > 0 {
            (f64::from(min_width) * scale)
                .round()
                .clamp(1.0, f64::from(i32::MAX)) as u32
        } else {
            1
        };
        phys_min_h = if min_height > 0 {
            (f64::from(min_height) * scale)
                .round()
                .clamp(1.0, f64::from(i32::MAX)) as u32
        } else {
            1
        };
        hints[5] = phys_min_w;
        hints[6] = phys_min_h;
    }

    let eff_max_w = max_width.filter(|&w| w > 0);
    let eff_max_h = max_height.filter(|&h| h > 0);
    if eff_max_w.is_some() || eff_max_h.is_some() {
        flags |= X11_WM_SIZE_HINT_P_MAX_SIZE;
        let raw_max_w = eff_max_w.map_or(i32::MAX as u32, |w| {
            (f64::from(w) * scale)
                .round()
                .clamp(1.0, f64::from(i32::MAX)) as u32
        });
        let raw_max_h = eff_max_h.map_or(i32::MAX as u32, |h| {
            (f64::from(h) * scale)
                .round()
                .clamp(1.0, f64::from(i32::MAX)) as u32
        });
        hints[7] = raw_max_w.max(phys_min_w);
        hints[8] = raw_max_h.max(phys_min_h);
    }

    hints[0] = flags;
    hints
}

#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn compute_interactive_resize_rect_clamped(
    start: ScreenRect,
    dir: ResizeDirection,
    dx: i32,
    dy: i32,
    min_w: u32,
    min_h: u32,
    max_w: Option<u32>,
    max_h: Option<u32>,
) -> ScreenRect {
    let min_w = i64::from(min_w.max(1));
    let min_h = i64::from(min_h.max(1));
    let max_w = max_w.filter(|&w| w > 0).map(|w| i64::from(w).max(min_w));
    let max_h = max_h.filter(|&h| h > 0).map(|h| i64::from(h).max(min_h));

    let mut left = i64::from(start.x);
    let mut top = i64::from(start.y);
    let mut right = left + i64::from(start.width.max(1));
    let mut bottom = top + i64::from(start.height.max(1));

    let clamp_east = |r: i64, l: i64| {
        let lo = l + min_w;
        let clamped = r.max(lo);
        max_w.map_or(clamped, |mw| clamped.min(l + mw))
    };
    let clamp_south = |b: i64, t: i64| {
        let lo = t + min_h;
        let clamped = b.max(lo);
        max_h.map_or(clamped, |mh| clamped.min(t + mh))
    };
    let clamp_west = |l: i64, r: i64| {
        let hi = r - min_w;
        let clamped = l.min(hi);
        max_w.map_or(clamped, |mw| clamped.max(r - mw))
    };
    let clamp_north = |t: i64, b: i64| {
        let hi = b - min_h;
        let clamped = t.min(hi);
        max_h.map_or(clamped, |mh| clamped.max(b - mh))
    };

    match dir {
        ResizeDirection::East => {
            right = clamp_east(right + i64::from(dx), left);
        }
        ResizeDirection::South => {
            bottom = clamp_south(bottom + i64::from(dy), top);
        }
        ResizeDirection::SouthEast => {
            right = clamp_east(right + i64::from(dx), left);
            bottom = clamp_south(bottom + i64::from(dy), top);
        }
        ResizeDirection::West => {
            left = clamp_west(left + i64::from(dx), right);
        }
        ResizeDirection::North => {
            top = clamp_north(top + i64::from(dy), bottom);
        }
        ResizeDirection::NorthWest => {
            left = clamp_west(left + i64::from(dx), right);
            top = clamp_north(top + i64::from(dy), bottom);
        }
        ResizeDirection::NorthEast => {
            right = clamp_east(right + i64::from(dx), left);
            top = clamp_north(top + i64::from(dy), bottom);
        }
        ResizeDirection::SouthWest => {
            left = clamp_west(left + i64::from(dx), right);
            bottom = clamp_south(bottom + i64::from(dy), top);
        }
    }

    ScreenRect::new(
        left.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        top.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        (right - left).clamp(1, i64::from(u32::MAX)) as u32,
        (bottom - top).clamp(1, i64::from(u32::MAX)) as u32,
    )
}

#[must_use]
pub fn compute_interactive_resize_rect(
    start: ScreenRect,
    dir: ResizeDirection,
    dx: i32,
    dy: i32,
    min_w: u32,
    min_h: u32,
) -> ScreenRect {
    compute_interactive_resize_rect_clamped(start, dir, dx, dy, min_w, min_h, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_linux_backend_env_accepts_valid_values_and_rejects_invalid() {
        assert_eq!(
            parse_linux_backend_env(None).expect("default"),
            LinuxBackendPreference::Auto
        );
        assert_eq!(
            parse_linux_backend_env(Some("  ")).expect("empty"),
            LinuxBackendPreference::Auto
        );
        assert_eq!(
            parse_linux_backend_env(Some("AUTO")).expect("auto"),
            LinuxBackendPreference::Auto
        );
        assert_eq!(
            parse_linux_backend_env(Some("Wayland")).expect("wayland"),
            LinuxBackendPreference::Wayland
        );
        assert_eq!(
            parse_linux_backend_env(Some("x11")).expect("x11"),
            LinuxBackendPreference::X11
        );
        let err = parse_linux_backend_env(Some("mir")).expect_err("invalid backend must error");
        assert!(err.to_string().contains("UNBOUND_LINUX_BACKEND"));
    }

    #[test]
    fn select_linux_backend_order_prioritizes_wayland_then_x11_in_auto_mode() {
        let both = LinuxDisplayEnv {
            wayland_display: Some("wayland-0".into()),
            wayland_socket: None,
            x11_display: Some(":0".into()),
        };
        assert_eq!(
            select_linux_backend_order(LinuxBackendPreference::Auto, &both).unwrap(),
            vec![LinuxBackendKind::Wayland, LinuxBackendKind::X11]
        );

        let x11_only = LinuxDisplayEnv {
            wayland_display: None,
            wayland_socket: None,
            x11_display: Some(":1".into()),
        };
        assert_eq!(
            select_linux_backend_order(LinuxBackendPreference::Auto, &x11_only).unwrap(),
            vec![LinuxBackendKind::X11]
        );

        let wayland_socket_only = LinuxDisplayEnv {
            wayland_display: None,
            wayland_socket: Some("3".into()),
            x11_display: None,
        };
        assert_eq!(
            select_linux_backend_order(LinuxBackendPreference::Auto, &wayland_socket_only).unwrap(),
            vec![LinuxBackendKind::Wayland]
        );

        let empty = LinuxDisplayEnv::default();
        assert_eq!(
            select_linux_backend_order(LinuxBackendPreference::X11, &empty).unwrap(),
            vec![LinuxBackendKind::X11]
        );
        assert!(select_linux_backend_order(LinuxBackendPreference::Auto, &empty).is_err());
    }

    #[test]
    fn x11_popup_placement_flips_and_clamps_on_negative_coordinate_secondary_monitor() {
        let work_area = ScreenRect::new(-1920, 0, 1920, 1040);
        let anchor = ScreenRect::new(-160, 960, 120, 32);
        let desired = ScreenRect::new(-160, 992, 240, 200);
        let placed = place_x11_popup_in_work_area(Some(anchor), desired, work_area);

        assert_eq!(placed.y, 760);
        assert!(placed.x >= work_area.x);
        assert!(placed.x + placed.width as i32 <= work_area.x + work_area.width as i32);
        assert!(placed.y >= work_area.y);
        assert!(placed.y + placed.height as i32 <= work_area.y + work_area.height as i32);
    }

    #[test]
    fn interactive_resize_rect_clamps_to_minimum_size_for_all_edges() {
        let start = ScreenRect::new(100, 200, 800, 600);
        assert_eq!(
            compute_interactive_resize_rect(start, ResizeDirection::SouthEast, 120, 80, 400, 300),
            ScreenRect::new(100, 200, 920, 680)
        );
        assert_eq!(
            compute_interactive_resize_rect(start, ResizeDirection::NorthWest, 600, 500, 400, 300),
            ScreenRect::new(500, 500, 400, 300)
        );
        assert_eq!(
            compute_interactive_resize_rect(start, ResizeDirection::East, -700, 50, 400, 300),
            ScreenRect::new(100, 200, 400, 600)
        );
    }

    #[test]
    fn x11_wm_normal_hints_encoding_covers_min_max_scaling_and_clearing() {
        let both = encode_x11_wm_normal_hints(640, 400, Some(1600), Some(1000), 1.5);
        assert_eq!(
            both[0],
            X11_WM_SIZE_HINT_P_MIN_SIZE | X11_WM_SIZE_HINT_P_MAX_SIZE
        );
        assert_eq!(both[5], 960);
        assert_eq!(both[6], 600);
        assert_eq!(both[7], 2400);
        assert_eq!(both[8], 1500);

        let min_only = encode_x11_wm_normal_hints(320, 240, None, None, 1.0);
        assert_eq!(min_only[0], X11_WM_SIZE_HINT_P_MIN_SIZE);
        assert_eq!(min_only[5], 320);
        assert_eq!(min_only[6], 240);
        assert_eq!(min_only[7], 0);
        assert_eq!(min_only[8], 0);

        let partial_max = encode_x11_wm_normal_hints(800, 600, Some(500), None, 1.0);
        assert_eq!(
            partial_max[0],
            X11_WM_SIZE_HINT_P_MIN_SIZE | X11_WM_SIZE_HINT_P_MAX_SIZE
        );
        assert_eq!(partial_max[7], 800);
        assert_eq!(partial_max[8], i32::MAX as u32);

        let cleared = encode_x11_wm_normal_hints(0, 0, None, None, 1.0);
        assert_eq!(cleared, [0u32; 18]);
    }

    #[test]
    fn linux_backend_global_positioning_capability_matches_protocol() {
        assert!(LinuxBackendKind::X11.supports_global_window_positioning());
        assert!(!LinuxBackendKind::Wayland.supports_global_window_positioning());
    }

    #[test]
    fn interactive_resize_rect_clamped_respects_max_bounds() {
        let start = ScreenRect::new(100, 200, 800, 600);
        assert_eq!(
            compute_interactive_resize_rect_clamped(
                start,
                ResizeDirection::SouthEast,
                1000,
                1000,
                400,
                300,
                Some(1200),
                Some(900),
            ),
            ScreenRect::new(100, 200, 1200, 900)
        );
        assert_eq!(
            compute_interactive_resize_rect_clamped(
                start,
                ResizeDirection::NorthWest,
                -1000,
                -1000,
                400,
                300,
                Some(1000),
                Some(800),
            ),
            ScreenRect::new(-100, 0, 1000, 800)
        );
    }
}
