use std::time::Instant;

use crate::floating::{FloatingWindowPolicy, WindowRole};
use crate::latency::LatencyTracker;
use crate::overlay_host::OcclusionMonitor;
use crate::pacing::{FramePacer, FramePacingConfig, PresentWaitPolicy};
use crate::resize::{Extent, ResizeAction, ResizeTracker};
use crate::win32_frame::WindowBackdropMaterial;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum WindowPosition {
    #[default]
    CenterPrimary,
    CenterActiveMonitor,
    SystemDefault,
    Logical {
        x: i32,
        y: i32,
    },
    Physical {
        x: i32,
        y: i32,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct WindowPlacement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub min_track_width: i32,
    pub min_track_height: i32,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl ScreenRect {
    #[must_use]
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowRegionRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl WindowRegionRect {
    #[must_use]
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowRegionPoint {
    pub x: i32,
    pub y: i32,
}

impl WindowRegionPoint {
    #[must_use]
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowRegionShape {
    Rect(WindowRegionRect),
    Polygon(Vec<WindowRegionPoint>),
}

impl WindowRegionShape {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Rect(rect) => rect.is_empty(),
            Self::Polygon(points) => points.len() < 3,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowRegion {
    pub shapes: Vec<WindowRegionShape>,
}

impl WindowRegion {
    #[must_use]
    pub fn from_rects(rects: impl IntoIterator<Item = WindowRegionRect>) -> Self {
        Self {
            shapes: rects.into_iter().map(WindowRegionShape::Rect).collect(),
        }
    }

    #[must_use]
    pub fn from_shapes(shapes: impl IntoIterator<Item = WindowRegionShape>) -> Self {
        Self {
            shapes: shapes.into_iter().collect(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.shapes.iter().all(WindowRegionShape::is_empty)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayWorkArea {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale_factor: f64,
    pub is_primary: bool,
}

#[must_use]
pub fn enumerate_monitor_work_areas() -> Vec<DisplayWorkArea> {
    #[cfg(windows)]
    {
        crate::win32_window::win32::enumerate_monitor_work_areas()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SurfaceAlpha {
    #[default]
    Opaque,
    PreMultiplied,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WindowCornerPreference {
    #[default]
    Default,
    DoNotRound,
    Round,
    RoundSmall,
}

impl WindowCornerPreference {
    #[must_use]
    pub const fn dwm_corner_preference_raw(self) -> u32 {
        match self {
            Self::Default => 0,
            Self::DoNotRound => 1,
            Self::Round => 2,
            Self::RoundSmall => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GhostPurpose {
    DragProxy,
    PreviewPopup,
    Custom(u64),
}

impl Default for GhostPurpose {
    fn default() -> Self {
        Self::Custom(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowLaunchToken(pub u64);

impl WindowLaunchToken {
    #[must_use]
    pub fn next() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_LAUNCH_TOKEN: AtomicU64 = AtomicU64::new(1);
        let raw = NEXT_LAUNCH_TOKEN.fetch_add(1, Ordering::Relaxed);
        if raw == 0 {
            Self(NEXT_LAUNCH_TOKEN.fetch_add(1, Ordering::Relaxed))
        } else {
            Self(raw)
        }
    }

    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowIconFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl WindowIconFrame {
    #[must_use]
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if width == 0 || height == 0 || rgba.len() != expected {
            return None;
        }
        Some(Self {
            width,
            height,
            rgba,
        })
    }

    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.width > 0
            && self.height > 0
            && (self.width as usize)
                .checked_mul(self.height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
                == Some(self.rgba.len())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowIcon {
    pub frames: Vec<WindowIconFrame>,
}

impl WindowIcon {
    #[must_use]
    pub fn from_frames(frames: Vec<WindowIconFrame>) -> Self {
        Self {
            frames: frames
                .into_iter()
                .filter(WindowIconFrame::is_valid)
                .collect(),
        }
    }

    #[must_use]
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        Some(Self {
            frames: vec![WindowIconFrame::new(width, height, rgba)?],
        })
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    #[must_use]
    pub fn best_frame(&self, target_size: u32) -> Option<&WindowIconFrame> {
        let mut best_ge: Option<&WindowIconFrame> = None;
        let mut largest: Option<&WindowIconFrame> = None;
        for frame in self.frames.iter().filter(|f| f.is_valid()) {
            let side = frame.width.min(frame.height);
            if side >= target_size && best_ge.is_none_or(|cur| side < cur.width.min(cur.height)) {
                best_ge = Some(frame);
            }
            if largest.is_none_or(|cur| side > cur.width.min(cur.height)) {
                largest = Some(frame);
            }
        }
        best_ge.or(largest)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub resizable: bool,
    pub decorations: bool,
    pub min_width: u32,
    pub min_height: u32,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub visible: bool,
    pub refresh: std::time::Duration,
    pub frame_pacing: FramePacingConfig,
    pub position: WindowPosition,
    pub initial_position: Option<(i32, i32)>,
    pub initial_maximized: bool,
    pub initial_normal_bounds: Option<ScreenRect>,
    pub surface_alpha: SurfaceAlpha,
    pub backdrop: Option<WindowBackdropMaterial>,
    pub role: WindowRole,
    pub floating_policy: FloatingWindowPolicy,
    pub ghost_purpose: Option<GhostPurpose>,
    pub launch_token: Option<WindowLaunchToken>,
    pub window_icon: Option<WindowIcon>,
    pub dark_window_icon: Option<WindowIcon>,
    pub corner_preference: WindowCornerPreference,
    pub borderless_shadow: bool,
    pub enable_file_drop: bool,
    pub enable_a11y: bool,
    pub defer_post_present_integrations: bool,
    pub win32_no_redirection_bitmap: bool,
    pub owner: Option<crate::windows::WindowId>,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            title: "Unbound UI".to_string(),
            width: 1280,
            height: 800,
            resizable: true,
            decorations: true,
            min_width: 320,
            min_height: 240,
            max_width: None,
            max_height: None,
            visible: true,
            refresh: crate::pacing::REFRESH_60,
            frame_pacing: FramePacingConfig::default(),
            position: WindowPosition::CenterPrimary,
            initial_position: None,
            initial_maximized: false,
            initial_normal_bounds: None,
            surface_alpha: SurfaceAlpha::Opaque,
            backdrop: None,
            role: WindowRole::Standard,
            floating_policy: FloatingWindowPolicy::default(),
            ghost_purpose: None,
            launch_token: None,
            window_icon: None,
            dark_window_icon: None,
            corner_preference: WindowCornerPreference::Default,
            borderless_shadow: true,
            enable_file_drop: true,
            enable_a11y: true,
            defer_post_present_integrations: false,
            win32_no_redirection_bitmap: false,
            owner: None,
        }
    }
}

impl WindowConfig {
    #[must_use]
    pub const fn with_owner(mut self, owner: Option<crate::windows::WindowId>) -> Self {
        self.owner = owner;
        self
    }

    #[must_use]
    pub const fn with_win32_no_redirection_bitmap(mut self, enabled: bool) -> Self {
        self.win32_no_redirection_bitmap = enabled;
        self
    }

    #[must_use]
    pub const fn with_file_drop(mut self, enabled: bool) -> Self {
        self.enable_file_drop = enabled;
        self
    }

    #[must_use]
    pub const fn with_a11y(mut self, enabled: bool) -> Self {
        self.enable_a11y = enabled;
        self
    }

    #[must_use]
    pub const fn with_defer_post_present_integrations(mut self, defer: bool) -> Self {
        self.defer_post_present_integrations = defer;
        self
    }

    #[must_use]
    pub const fn with_frame_pacing(mut self, frame_pacing: FramePacingConfig) -> Self {
        self.frame_pacing = frame_pacing;
        self
    }

    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    #[must_use]
    pub const fn with_size(mut self, width: u32, height: u32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    #[must_use]
    pub const fn with_min_size(mut self, min_width: u32, min_height: u32) -> Self {
        self.min_width = min_width;
        self.min_height = min_height;
        self
    }

    #[must_use]
    pub const fn with_max_size(mut self, max_width: Option<u32>, max_height: Option<u32>) -> Self {
        self.max_width = max_width;
        self.max_height = max_height;
        self
    }

    #[must_use]
    pub const fn with_position(mut self, position: WindowPosition) -> Self {
        self.position = position;
        self
    }

    #[must_use]
    pub const fn centered(mut self) -> Self {
        self.position = WindowPosition::CenterPrimary;
        self
    }

    #[must_use]
    pub const fn centered_on_active_monitor(mut self) -> Self {
        self.position = WindowPosition::CenterActiveMonitor;
        self
    }

    #[must_use]
    pub const fn at_logical(mut self, x: i32, y: i32) -> Self {
        self.position = WindowPosition::Logical { x, y };
        self
    }

    #[must_use]
    pub const fn at_physical(mut self, x: i32, y: i32) -> Self {
        self.position = WindowPosition::Physical { x, y };
        self
    }

    #[must_use]
    pub const fn with_initial_position(mut self, pos: Option<(i32, i32)>) -> Self {
        self.initial_position = pos;
        self
    }

    #[must_use]
    pub const fn with_initial_maximized(mut self, maximized: bool) -> Self {
        self.initial_maximized = maximized;
        self
    }

    #[must_use]
    pub const fn with_initial_normal_bounds(mut self, bounds: ScreenRect) -> Self {
        self.initial_normal_bounds = Some(bounds);
        self
    }

    #[must_use]
    pub const fn with_surface_alpha(mut self, alpha: SurfaceAlpha) -> Self {
        self.surface_alpha = alpha;
        self
    }

    #[must_use]
    pub const fn with_backdrop(mut self, backdrop: Option<WindowBackdropMaterial>) -> Self {
        self.backdrop = backdrop;
        self
    }

    #[must_use]
    pub const fn with_corner_preference(mut self, preference: WindowCornerPreference) -> Self {
        self.corner_preference = preference;
        self
    }

    #[must_use]
    pub const fn with_borderless_shadow(mut self, enabled: bool) -> Self {
        self.borderless_shadow = enabled;
        self
    }

    #[must_use]
    pub const fn with_role(mut self, role: WindowRole) -> Self {
        self.role = role;
        self.floating_policy = FloatingWindowPolicy::for_role(role);
        self
    }

    #[must_use]
    pub const fn with_floating_policy(mut self, policy: FloatingWindowPolicy) -> Self {
        self.floating_policy = policy;
        self
    }

    #[must_use]
    pub const fn with_ghost_purpose(mut self, purpose: GhostPurpose) -> Self {
        self.ghost_purpose = Some(purpose);
        self.floating_policy.ghost_purpose = Some(purpose);
        self
    }

    #[must_use]
    pub const fn with_launch_token(mut self, token: WindowLaunchToken) -> Self {
        self.launch_token = Some(token);
        self
    }

    #[must_use]
    pub fn with_window_icon(mut self, icon: WindowIcon) -> Self {
        self.window_icon = Some(icon);
        self
    }

    #[must_use]
    pub fn with_dark_window_icon(mut self, icon: WindowIcon) -> Self {
        self.dark_window_icon = Some(icon);
        self
    }

    #[must_use]
    pub fn with_themed_window_icon(mut self, light: WindowIcon, dark: WindowIcon) -> Self {
        self.window_icon = Some(light);
        self.dark_window_icon = Some(dark);
        self
    }

    #[must_use]
    pub fn resolved_window_icon(&self, dark: bool) -> Option<&WindowIcon> {
        if dark {
            self.dark_window_icon.as_ref().or(self.window_icon.as_ref())
        } else {
            self.window_icon.as_ref().or(self.dark_window_icon.as_ref())
        }
    }

    #[must_use]
    pub const fn ghost(mut self) -> Self {
        self.role = WindowRole::Ghost;
        self.floating_policy = FloatingWindowPolicy::ghost_default();
        self.decorations = false;
        self.resizable = false;
        self.corner_preference = WindowCornerPreference::DoNotRound;
        self.borderless_shadow = false;
        self.enable_file_drop = false;
        self
    }

    #[must_use]
    pub const fn ghost_with_purpose(mut self, purpose: GhostPurpose) -> Self {
        self.role = WindowRole::Ghost;
        self.floating_policy = FloatingWindowPolicy::ghost_with_purpose(purpose);
        self.ghost_purpose = Some(purpose);
        self.decorations = false;
        self.resizable = false;
        self.corner_preference = WindowCornerPreference::DoNotRound;
        self.borderless_shadow = false;
        self.enable_file_drop = false;
        self
    }

    #[must_use]
    pub const fn floating_island(mut self) -> Self {
        self.role = WindowRole::FloatingIsland;
        self.floating_policy = FloatingWindowPolicy::floating_island_default();
        self.decorations = false;
        self
    }

    #[must_use]
    pub const fn effective_min_size(&self) -> (u32, u32) {
        let w = if self.width > 0 { self.width } else { 1 };
        let h = if self.height > 0 { self.height } else { 1 };
        let min_w = if self.min_width > w {
            w
        } else {
            self.min_width
        };
        let min_h = if self.min_height > h {
            h
        } else {
            self.min_height
        };
        (min_w, min_h)
    }

    #[must_use]
    pub const fn effective_max_size(&self) -> (Option<u32>, Option<u32>) {
        let (min_w, min_h) = self.effective_min_size();
        let max_w = match self.max_width {
            Some(w) if w > 0 => Some(if w < min_w { min_w } else { w }),
            _ => None,
        };
        let max_h = match self.max_height {
            Some(h) if h > 0 => Some(if h < min_h { min_h } else { h }),
            _ => None,
        };
        (max_w, max_h)
    }
}

#[must_use]
pub fn resolve_window_placement(
    config: &WindowConfig,
    work_area: (i32, i32, i32, i32),
    scale_factor: f64,
) -> WindowPlacement {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let (eff_min_w, eff_min_h) = config.effective_min_size();
    let (eff_max_w, eff_max_h) = config.effective_max_size();
    let mut logical_w = config.width.max(eff_min_w).max(1);
    let mut logical_h = config.height.max(eff_min_h).max(1);
    if let Some(max_w) = eff_max_w {
        logical_w = logical_w.min(max_w);
    }
    if let Some(max_h) = eff_max_h {
        logical_h = logical_h.min(max_h);
    }

    let width = (f64::from(logical_w) * scale).round().max(1.0) as i32;
    let height = (f64::from(logical_h) * scale).round().max(1.0) as i32;
    let min_track_width = if eff_min_w > 0 {
        (f64::from(eff_min_w) * scale).round().max(1.0) as i32
    } else {
        0
    };
    let min_track_height = if eff_min_h > 0 {
        (f64::from(eff_min_h) * scale).round().max(1.0) as i32
    } else {
        0
    };

    let (work_left, work_top, work_right, work_bottom) = work_area;
    let work_w = work_right.saturating_sub(work_left).max(1);
    let work_h = work_bottom.saturating_sub(work_top).max(1);

    let (x, y) = if let Some((ix, iy)) = config.initial_position {
        (ix, iy)
    } else {
        match config.position {
            WindowPosition::CenterPrimary | WindowPosition::CenterActiveMonitor => {
                let cx = work_left.saturating_add((work_w.saturating_sub(width) / 2).max(0));
                let cy = work_top.saturating_add((work_h.saturating_sub(height) / 2).max(0));
                (cx, cy)
            }
            WindowPosition::Logical { x, y } => (
                work_left.saturating_add((f64::from(x) * scale).round() as i32),
                work_top.saturating_add((f64::from(y) * scale).round() as i32),
            ),
            WindowPosition::Physical { x, y } => (x, y),
            WindowPosition::SystemDefault => {
                let offset = (48.0 * scale).round() as i32;
                (
                    work_left.saturating_add(offset.min(work_w.saturating_sub(width).max(0))),
                    work_top.saturating_add(offset.min(work_h.saturating_sub(height).max(0))),
                )
            }
        }
    };

    WindowPlacement {
        x,
        y,
        width,
        height,
        min_track_width,
        min_track_height,
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub meta: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ButtonState {
    Pressed,
    Released,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
    Other(u16),
}

impl MouseButton {
    #[must_use]
    pub const fn from_win32_xbutton(xbutton: u16) -> Self {
        match xbutton {
            1 => Self::Back,
            2 => Self::Forward,
            other => Self::Other(other),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlatformKey {
    Character(String),
    Named(String),
    Other(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlatformEvent {
    Resized(Extent),
    RecreateSwapchain(Extent),
    ScaleFactorChanged(f64),
    Moved {
        x: i32,
        y: i32,
    },
    CursorMoved {
        x: f64,
        y: f64,
    },
    PointerRaw {
        dx: f64,
        dy: f64,
    },
    MouseInput {
        state: ButtonState,
        button: MouseButton,
    },
    MouseWheel {
        delta_x: f64,
        delta_y: f64,
    },
    KeyInput {
        state: ButtonState,
        key: PlatformKey,
        repeat: bool,
        scan_code: u32,
        physical_key: Option<PlatformKey>,
    },
    ModifiersChanged(Modifiers),
    Focused(bool),
    ActiveChanged(bool),
    VisibilityChanged(bool),
    Occluded(bool),
    Minimized(bool),
    ThemeChanged {
        dark: bool,
    },
    SystemAccentChanged {
        color: [u8; 4],
    },
    TransparencyChanged {
        enabled: bool,
    },
    LocaleFormatChanged,
    WallpaperChanged,
    DisplayTopologyChanged,
    MonitorChanged {
        monitor_id: isize,
    },
    VirtualDesktopChanged,
    SystemSession(SystemSessionEvent),
    HighContrastChanged {
        enabled: bool,
    },
    ClipboardChanged {
        sequence_number: u64,
    },
    FileHover(PlatformFileDropEvent),
    FileDrop(PlatformFileDropEvent),
    FileHoverCancelled,
    Ime(ImeEvent),
    RedrawRequested,
    CaptureLost,
    PopupDismissed {
        id: u64,
    },
    MinimizeRequested,
    CloseRequested,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemSessionEvent {
    SessionLocked,
    SessionUnlocked,
    SessionSwitched,
    PowerSuspending,
    PowerResumed,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlatformFileDropEvent {
    pub paths: Vec<std::path::PathBuf>,
    pub pos: Option<(f32, f32)>,
    pub modifiers: Modifiers,
}

impl PlatformFileDropEvent {
    #[must_use]
    pub const fn new(
        paths: Vec<std::path::PathBuf>,
        pos: Option<(f32, f32)>,
        modifiers: Modifiers,
    ) -> Self {
        Self {
            paths,
            pos,
            modifiers,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImeEvent {
    Enabled,
    Preedit(String, Option<(usize, usize)>),
    Commit(String),
    Disabled,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImeState {
    pub enabled: bool,
    pub preedit: String,
    pub selection: Option<(usize, usize)>,
}

impl ImeState {
    pub fn apply(&mut self, event: &ImeEvent) {
        match event {
            ImeEvent::Enabled => self.enabled = true,
            ImeEvent::Preedit(text, selection) => {
                self.enabled = true;
                self.preedit.clone_from(text);
                self.selection = *selection;
            }
            ImeEvent::Commit(_) => {
                self.enabled = false;
                self.preedit.clear();
                self.selection = None;
            }
            ImeEvent::Disabled => {
                self.enabled = false;
                self.preedit.clear();
                self.selection = None;
            }
        }
    }

    #[must_use]
    pub fn preedit(&self) -> &str {
        &self.preedit
    }

    #[must_use]
    pub fn is_preedit_active(&self) -> bool {
        self.enabled && !self.preedit.is_empty()
    }

    pub fn clear(&mut self) {
        self.preedit.clear();
        self.selection = None;
    }
}

#[derive(Debug)]
pub enum PlatformError {
    Window(String),
    EventLoop(String),
}

impl core::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Window(message) => write!(f, "window error: {message}"),
            Self::EventLoop(message) => write!(f, "event loop error: {message}"),
        }
    }
}

impl std::error::Error for PlatformError {}

#[derive(Debug)]
pub struct PlatformState {
    pub resize: ResizeTracker,
    pub latency: LatencyTracker,
    pub pacer: FramePacer,
    pub present: PresentWaitPolicy,
    pub scale_factor: f64,
    pub modifiers: Modifiers,
    pub focused: bool,
    pub visible: bool,
    pub occluded: bool,
    pub minimized: bool,
    pub occlusion: OcclusionMonitor,
    pub ime: ImeState,
    pressed_mouse_buttons: u32,
    pub pointer_captured: bool,
    resize_anchor: crate::resize::ResizeAnchor,
    modal_resize_active: bool,
    surface_exposed: bool,
}

impl PlatformState {
    #[must_use]
    pub fn new(config: &WindowConfig, extent: Extent, present: PresentWaitPolicy) -> Self {
        let initial_hz = crate::pacing::initial_refresh_hz_from_interval(config.refresh);
        let mut pacer = FramePacer::with_config(config.frame_pacing, initial_hz);
        pacer.set_visible(config.visible);
        let mut occlusion = OcclusionMonitor::new();
        occlusion.set_visible(config.visible);
        Self {
            resize: ResizeTracker::with_default_settle(extent),
            latency: LatencyTracker::new(),
            pacer,
            present,
            scale_factor: 1.0,
            modifiers: Modifiers::default(),
            focused: true,
            visible: config.visible,
            occluded: false,
            minimized: false,
            occlusion,
            ime: ImeState::default(),
            pressed_mouse_buttons: 0,
            pointer_captured: false,
            resize_anchor: crate::resize::ResizeAnchor::NONE,
            modal_resize_active: false,
            surface_exposed: false,
        }
    }

    pub fn set_pointer_captured(&mut self, captured: bool) {
        self.pointer_captured = captured;
    }

    #[must_use]
    pub const fn resize_anchor(&self) -> crate::resize::ResizeAnchor {
        self.resize_anchor
    }

    pub fn set_resize_anchor(&mut self, anchor: crate::resize::ResizeAnchor) {
        self.resize_anchor = anchor;
    }

    #[must_use]
    pub const fn is_modal_resize_active(&self) -> bool {
        self.modal_resize_active
    }

    pub fn set_modal_resize_active(&mut self, active: bool) {
        self.modal_resize_active = active;
    }

    pub fn mark_surface_exposed(&mut self) {
        self.surface_exposed = true;
    }

    #[must_use]
    pub fn take_surface_exposed(&mut self) -> bool {
        std::mem::take(&mut self.surface_exposed)
    }

    #[must_use]
    pub const fn has_pressed_mouse_button(&self) -> bool {
        self.pressed_mouse_buttons != 0
    }

    #[must_use]
    pub const fn is_pointer_dragging_or_captured(&self) -> bool {
        self.pressed_mouse_buttons != 0 || self.pointer_captured
    }

    #[must_use]
    pub fn ime_preedit_active(&self) -> bool {
        self.ime.is_preedit_active()
    }

    pub fn set_present_extensions(&mut self, extensions: &[String]) {
        self.present = PresentWaitPolicy::from_extensions(extensions);
    }

    pub fn poll_resize(&mut self, now: Instant) -> Option<Extent> {
        match self.resize.poll(now) {
            ResizeAction::None => None,
            ResizeAction::Recreate(extent) => Some(extent),
        }
    }
}

pub fn apply(state: &mut PlatformState, event: &PlatformEvent, now: Instant) -> Vec<PlatformEvent> {
    let mut out = Vec::with_capacity(if matches!(event, PlatformEvent::Resized(_)) {
        2
    } else {
        1
    });
    match event {
        PlatformEvent::Resized(extent) => {
            state.pacer.request_immediate(now);
            out.push(PlatformEvent::Resized(*extent));
            if let ResizeAction::Recreate(new) = state.resize.on_resized(*extent, now) {
                out.push(PlatformEvent::RecreateSwapchain(new));
            }
        }
        PlatformEvent::Moved { .. } => {
            if !state.resize_anchor.is_active() {
                state.pacer.request_immediate(now);
            }
            out.push(event.clone());
        }
        PlatformEvent::ScaleFactorChanged(factor) => {
            let safe_factor = if factor.is_finite() && *factor > 0.0 {
                *factor
            } else if state.scale_factor.is_finite() && state.scale_factor > 0.0 {
                state.scale_factor
            } else {
                1.0
            };
            state.scale_factor = safe_factor;
            state.pacer.request_immediate(now);
            out.push(PlatformEvent::ScaleFactorChanged(safe_factor));
        }
        PlatformEvent::CursorMoved { .. } => {
            state.latency.on_input(now);
            if state.is_pointer_dragging_or_captured() {
                state.pacer.note_interaction(now);
            } else {
                state.pacer.note_activity(now);
            }
            out.push(event.clone());
        }
        PlatformEvent::PointerRaw { .. } => {
            state.latency.on_input(now);
            state.pacer.note_interaction(now);
            out.push(event.clone());
        }
        PlatformEvent::MouseInput {
            state: btn_state,
            button,
        } => {
            let bit = mouse_button_bit(*button);
            match btn_state {
                ButtonState::Pressed => state.pressed_mouse_buttons |= bit,
                ButtonState::Released => state.pressed_mouse_buttons &= !bit,
            }
            state.latency.on_input(now);
            state.pacer.note_interaction(now);
            out.push(event.clone());
        }
        PlatformEvent::MouseWheel { .. } => {
            state.latency.on_input(now);
            state.pacer.note_interaction(now);
            out.push(event.clone());
        }
        PlatformEvent::KeyInput { .. } => {
            state.latency.on_input(now);
            state.pacer.note_interaction(now);
            out.push(event.clone());
        }
        PlatformEvent::ModifiersChanged(mods) => {
            state.modifiers = *mods;
            out.push(PlatformEvent::ModifiersChanged(*mods));
        }
        PlatformEvent::Focused(focused) => {
            state.focused = *focused;
            if !*focused {
                state.pressed_mouse_buttons = 0;
                state.pointer_captured = false;
            }
            state.pacer.set_focused(*focused);
            state.occlusion.set_focused(*focused);
            state.pacer.note_activity(now);
            if *focused {
                state.pacer.request_frame(now);
            }
            out.push(PlatformEvent::Focused(*focused));
        }
        PlatformEvent::ActiveChanged(active) => {
            state.pacer.note_activity(now);
            if *active {
                state.pacer.request_frame(now);
            }
            out.push(PlatformEvent::ActiveChanged(*active));
        }
        PlatformEvent::VisibilityChanged(visible) => {
            state.visible = *visible;
            state.pacer.set_visible(*visible);
            state.occlusion.set_visible(*visible);
            if *visible {
                state.pacer.request_frame(now);
            }
            out.push(PlatformEvent::VisibilityChanged(*visible));
        }
        PlatformEvent::Occluded(occluded) => {
            state.occluded = *occluded;
            state.pacer.set_occluded(*occluded);
            state.occlusion.set_occluded(*occluded);
            if !*occluded {
                state.pacer.request_frame(now);
            }
            out.push(PlatformEvent::Occluded(*occluded));
        }
        PlatformEvent::Minimized(minimized) => {
            state.minimized = *minimized;
            state.pacer.set_minimized(*minimized);
            state.occlusion.set_minimized(*minimized);
            if !*minimized {
                state.pacer.request_frame(now);
            }
            out.push(PlatformEvent::Minimized(*minimized));
        }
        PlatformEvent::ThemeChanged { dark } => {
            out.push(PlatformEvent::ThemeChanged { dark: *dark });
        }
        PlatformEvent::SystemAccentChanged { color } => {
            out.push(PlatformEvent::SystemAccentChanged { color: *color });
        }
        PlatformEvent::TransparencyChanged { enabled } => {
            out.push(PlatformEvent::TransparencyChanged { enabled: *enabled });
        }
        PlatformEvent::LocaleFormatChanged => {
            out.push(PlatformEvent::LocaleFormatChanged);
        }
        PlatformEvent::WallpaperChanged => {
            out.push(PlatformEvent::WallpaperChanged);
        }
        PlatformEvent::DisplayTopologyChanged => {
            out.push(PlatformEvent::DisplayTopologyChanged);
        }
        PlatformEvent::MonitorChanged { monitor_id } => {
            out.push(PlatformEvent::MonitorChanged {
                monitor_id: *monitor_id,
            });
        }
        PlatformEvent::VirtualDesktopChanged => {
            out.push(PlatformEvent::VirtualDesktopChanged);
        }
        PlatformEvent::SystemSession(session) => {
            out.push(PlatformEvent::SystemSession(*session));
        }
        PlatformEvent::HighContrastChanged { enabled } => {
            out.push(PlatformEvent::HighContrastChanged { enabled: *enabled });
        }
        PlatformEvent::ClipboardChanged { sequence_number } => {
            out.push(PlatformEvent::ClipboardChanged {
                sequence_number: *sequence_number,
            });
        }
        PlatformEvent::FileHover(ev) => {
            state.latency.on_input(now);
            state.pacer.note_interaction(now);
            out.push(PlatformEvent::FileHover(ev.clone()));
        }
        PlatformEvent::FileDrop(ev) => {
            state.latency.on_input(now);
            state.pacer.note_interaction(now);
            out.push(PlatformEvent::FileDrop(ev.clone()));
        }
        PlatformEvent::FileHoverCancelled => out.push(PlatformEvent::FileHoverCancelled),
        PlatformEvent::Ime(ime) => {
            state.ime.apply(ime);
            state.latency.on_input(now);
            state.pacer.note_interaction(now);
            out.push(PlatformEvent::Ime(ime.clone()));
        }
        PlatformEvent::CaptureLost => {
            state.pointer_captured = false;
            state.pressed_mouse_buttons = 0;
            state.latency.on_input(now);
            state.pacer.request_frame(now);
            out.push(PlatformEvent::CaptureLost);
        }
        PlatformEvent::RedrawRequested => {
            state.pacer.request_frame(now);
            out.push(PlatformEvent::RedrawRequested);
        }
        PlatformEvent::PopupDismissed { id } => {
            out.push(PlatformEvent::PopupDismissed { id: *id });
        }
        PlatformEvent::MinimizeRequested => out.push(PlatformEvent::MinimizeRequested),
        PlatformEvent::CloseRequested => out.push(PlatformEvent::CloseRequested),
        PlatformEvent::RecreateSwapchain(extent) => {
            out.push(PlatformEvent::RecreateSwapchain(*extent));
        }
    }
    out
}

#[inline]
const fn mouse_button_bit(button: MouseButton) -> u32 {
    match button {
        MouseButton::Left => 1 << 0,
        MouseButton::Right => 1 << 1,
        MouseButton::Middle => 1 << 2,
        MouseButton::Back => 1 << 3,
        MouseButton::Forward => 1 << 4,
        MouseButton::Other(code) => 1u32 << (5 + (code % 27)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pacing::PresentSync;

    #[test]
    fn default_window_config_centers_on_primary_and_never_jumps_size_on_move() {
        let example_cfg = WindowConfig {
            title: "01 — Hello Counter".to_string(),
            width: 800,
            height: 600,
            ..Default::default()
        };
        assert_eq!(example_cfg.position, WindowPosition::CenterPrimary);
        let (min_w, min_h) = example_cfg.effective_min_size();
        assert!(min_w <= example_cfg.width);
        assert!(min_h <= example_cfg.height);

        let placement = resolve_window_placement(&example_cfg, (0, 0, 1920, 1040), 1.0);
        assert_eq!(placement.width, 800);
        assert_eq!(placement.height, 600);
        assert_eq!(placement.x, (1920 - 800) / 2);
        assert_eq!(placement.y, (1040 - 600) / 2);
        assert!(placement.min_track_width <= placement.width);
        assert!(placement.min_track_height <= placement.height);
    }

    #[test]
    fn effective_min_size_clamps_oversized_minimums_to_initial_dimensions() {
        let cfg = WindowConfig {
            width: 800,
            height: 600,
            min_width: 960,
            min_height: 720,
            ..Default::default()
        };
        assert_eq!(cfg.effective_min_size(), (800, 600));
        let placement = resolve_window_placement(&cfg, (0, 0, 2560, 1400), 1.5);
        assert_eq!(placement.width, 1200);
        assert_eq!(placement.height, 900);
        assert_eq!(placement.min_track_width, 1200);
        assert_eq!(placement.min_track_height, 900);
    }

    #[test]
    fn effective_max_size_normalizes_bounds_and_clamps_initial_placement() {
        let default_cfg = WindowConfig::default();
        assert_eq!(default_cfg.effective_max_size(), (None, None));

        let zero_cfg = WindowConfig::default().with_max_size(Some(0), Some(0));
        assert_eq!(zero_cfg.effective_max_size(), (None, None));

        let inverted_cfg = WindowConfig::default()
            .with_size(800, 600)
            .with_min_size(500, 400)
            .with_max_size(Some(300), Some(1000));
        assert_eq!(inverted_cfg.effective_max_size(), (Some(500), Some(1000)));
        let placement = resolve_window_placement(&inverted_cfg, (0, 0, 1920, 1040), 1.5);
        assert_eq!(placement.width, 750);
        assert_eq!(placement.height, 900);

        let capped_cfg = WindowConfig::default()
            .with_size(1600, 1200)
            .with_min_size(400, 300)
            .with_max_size(Some(1000), Some(700));
        let capped = resolve_window_placement(&capped_cfg, (0, 0, 2560, 1440), 1.0);
        assert_eq!(capped.width, 1000);
        assert_eq!(capped.height, 700);
    }

    #[test]
    fn custom_window_positions_resolve_accurately_across_dpi_scales() {
        let work_area = (100, 40, 2020, 1120);
        let logical_cfg = WindowConfig::default()
            .with_size(800, 600)
            .at_logical(50, 60);
        let p_logical = resolve_window_placement(&logical_cfg, work_area, 1.5);
        assert_eq!(p_logical.x, 100 + 75);
        assert_eq!(p_logical.y, 40 + 90);
        assert_eq!(p_logical.width, 1200);
        assert_eq!(p_logical.height, 900);

        let physical_cfg = WindowConfig::default()
            .with_size(800, 600)
            .at_physical(320, 180);
        let p_phys = resolve_window_placement(&physical_cfg, work_area, 1.5);
        assert_eq!(p_phys.x, 320);
        assert_eq!(p_phys.y, 180);
    }

    #[test]
    fn a_resize_event_produces_a_swapchain_recreation_immediately() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();
        let out = apply(
            &mut state,
            &PlatformEvent::Resized(Extent::new(1000, 700)),
            now,
        );
        assert_eq!(
            out,
            vec![
                PlatformEvent::Resized(Extent::new(1000, 700)),
                PlatformEvent::RecreateSwapchain(Extent::new(1000, 700)),
            ],
            "the resize must not be swallowed and the chain must follow at once"
        );
    }

    #[test]
    fn a_resize_wakes_the_frame_scheduler() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();
        state.pacer.on_present(now);
        assert!(
            !state.pacer.should_render(now),
            "the pacer must not be due yet"
        );
        apply(
            &mut state,
            &PlatformEvent::Resized(Extent::new(1000, 700)),
            now,
        );
        assert!(
            state.pacer.should_render(now),
            "a resize must make the next frame due right away"
        );
    }

    #[test]
    fn moved_suppresses_wake_only_when_resize_anchor_is_active() {
        let config = WindowConfig::default();
        let now = Instant::now();

        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state.pacer.on_present(now);
        state.set_modal_resize_active(true);
        state.set_resize_anchor(crate::resize::ResizeAnchor::NONE);
        let out = apply(&mut state, &PlatformEvent::Moved { x: 100, y: 120 }, now);
        assert_eq!(out, vec![PlatformEvent::Moved { x: 100, y: 120 }]);
        assert!(
            state.pacer.should_render(now),
            "Pure title-bar drag-move with ResizeAnchor::NONE must still wake the pacer"
        );

        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state.pacer.on_present(now);
        state.set_resize_anchor(crate::resize::ResizeAnchor::new(true, true));
        let out = apply(&mut state, &PlatformEvent::Moved { x: 96, y: 112 }, now);
        assert_eq!(out, vec![PlatformEvent::Moved { x: 96, y: 112 }]);
        assert!(
            !state.pacer.should_render(now),
            "Moved with active ResizeAnchor must wait for the trailing WM_SIZE"
        );
    }

    #[test]
    fn a_move_wakes_the_frame_scheduler_without_resizing() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();
        state.pacer.on_present(now);
        assert!(!state.pacer.should_render(now));
        let out = apply(&mut state, &PlatformEvent::Moved { x: 120, y: 80 }, now);
        assert_eq!(out, vec![PlatformEvent::Moved { x: 120, y: 80 }]);
        assert!(state.pacer.should_render(now));
    }

    #[test]
    fn a_committed_size_is_not_committed_twice() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();
        let out = apply(
            &mut state,
            &PlatformEvent::Resized(Extent::new(1000, 700)),
            now,
        );
        assert!(
            out.contains(&PlatformEvent::RecreateSwapchain(Extent::new(1000, 700))),
            "the first message must rebuild the chain"
        );

        assert_eq!(
            state.poll_resize(now + std::time::Duration::from_millis(5)),
            None,
            "the size was already committed"
        );
        assert_eq!(
            state.poll_resize(now + std::time::Duration::from_millis(60)),
            None,
            "a committed size is not committed twice"
        );
    }

    #[test]
    fn the_present_policy_follows_the_device_extensions() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        assert_eq!(state.present.sync(), PresentSync::Immediate);

        state.set_present_extensions(&[
            "VK_KHR_swapchain".to_string(),
            "VK_KHR_present_wait".to_string(),
        ]);
        assert_eq!(state.present.sync(), PresentSync::WaitForPresent);
        assert!(state.present.can_wait_for_present());
    }

    #[test]
    fn input_events_reach_the_application() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();
        let events = [
            PlatformEvent::CursorMoved { x: 10.0, y: 20.0 },
            PlatformEvent::MouseInput {
                state: ButtonState::Pressed,
                button: MouseButton::Left,
            },
            PlatformEvent::MouseWheel {
                delta_x: 0.0,
                delta_y: -1.0,
            },
            PlatformEvent::KeyInput {
                state: ButtonState::Pressed,
                key: PlatformKey::Character("t".to_string()),
                repeat: false,
                scan_code: 0x14,
                physical_key: Some(PlatformKey::Character("t".to_string())),
            },
        ];
        for event in &events {
            assert_eq!(
                apply(&mut state, event, now),
                vec![event.clone()],
                "{event:?} must be forwarded unchanged"
            );
        }
        state
            .latency
            .on_present(now + std::time::Duration::from_millis(4));
        assert!(state.latency.last().is_some());
    }

    #[test]
    fn input_and_wheel_events_are_forwarded_to_the_application() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();

        let events = [
            PlatformEvent::CursorMoved { x: 10.0, y: 20.0 },
            PlatformEvent::MouseWheel {
                delta_x: 0.0,
                delta_y: 40.0,
            },
            PlatformEvent::MouseInput {
                state: ButtonState::Pressed,
                button: MouseButton::Left,
            },
            PlatformEvent::KeyInput {
                state: ButtonState::Pressed,
                key: PlatformKey::Character("t".to_string()),
                repeat: false,
                scan_code: 0x14,
                physical_key: Some(PlatformKey::Character("t".to_string())),
            },
            PlatformEvent::ModifiersChanged(Modifiers {
                shift: true,
                ..Modifiers::default()
            }),
            PlatformEvent::Focused(false),
            PlatformEvent::VisibilityChanged(false),
        ];
        for event in &events {
            let out = apply(&mut state, event, now);
            assert!(
                out.iter().any(|forwarded| forwarded == event),
                "{event:?} must be forwarded: {out:?}"
            );
        }
        assert!(state.modifiers.shift);
    }

    #[test]
    fn a_preedit_marks_the_ime_as_owning_text() {
        let mut ime = ImeState::default();
        ime.apply(&ImeEvent::Preedit("ni".to_string(), Some((2, 2))));
        assert!(ime.enabled, "a preedit means the IME now owns the text");
        assert_eq!(ime.preedit(), "ni");
        assert_eq!(ime.selection, Some((2, 2)));
    }

    #[test]
    fn successive_preedits_keep_only_the_latest_composition() {
        let mut ime = ImeState::default();
        ime.apply(&ImeEvent::Preedit("n".to_string(), None));
        ime.apply(&ImeEvent::Preedit("ni".to_string(), None));
        ime.apply(&ImeEvent::Preedit("nihao".to_string(), Some((5, 5))));
        assert_eq!(ime.preedit(), "nihao");
        assert_eq!(ime.selection, Some((5, 5)));
        assert!(ime.enabled);
    }

    #[test]
    fn a_commit_clears_the_composition_and_releases_the_ime() {
        let mut ime = ImeState::default();
        ime.apply(&ImeEvent::Preedit("ni".to_string(), Some((2, 2))));
        ime.apply(&ImeEvent::Commit("hello".to_string()));
        assert_eq!(ime.preedit(), "");
        assert_eq!(ime.selection, None);
        assert!(!ime.enabled, "a commit means the IME no longer owns text");
    }

    #[test]
    fn disabling_the_ime_clears_the_composition_and_releases_the_text() {
        let mut ime = ImeState::default();
        ime.apply(&ImeEvent::Preedit("ni".to_string(), Some((2, 2))));
        ime.apply(&ImeEvent::Disabled);
        assert!(!ime.enabled);
        assert_eq!(ime.preedit(), "");
        assert_eq!(ime.selection, None);
    }

    #[test]
    fn repeated_character_keys_during_a_preedit_leave_the_composition_intact() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();
        apply(
            &mut state,
            &PlatformEvent::Ime(ImeEvent::Preedit("ni".to_string(), None)),
            now,
        );
        assert!(state.ime.enabled);

        assert!(state.ime_preedit_active());
        let repeated = PlatformEvent::KeyInput {
            state: ButtonState::Pressed,
            key: PlatformKey::Character("n".to_string()),
            repeat: true,
            scan_code: 0x31,
            physical_key: Some(PlatformKey::Character("n".to_string())),
        };
        let out = apply(&mut state, &repeated, now);
        assert!(
            out.contains(&repeated),
            "the key must still reach the host, which decides whether it is IME-owned"
        );
        assert!(state.ime.enabled);
        assert_eq!(state.ime.preedit(), "ni");
    }

    #[test]
    fn apply_drives_pacer_and_occlusion_monitor_across_throttle_events() {
        use crate::pacing::{RenderThrottlePolicy, RenderThrottleState};
        use std::time::Duration;

        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state.pacer.set_throttle_policy(RenderThrottlePolicy {
            active_fps: 120,
            unfocused_idle_fps: Some(10),
            idle_grace_ms: 500,
            suspend_when_occluded: true,
            suspend_when_minimized: true,
        });

        let t0 = Instant::now();
        state.pacer.on_present(t0);

        let out = apply(&mut state, &PlatformEvent::Focused(false), t0);
        assert_eq!(out, vec![PlatformEvent::Focused(false)]);
        assert!(!state.focused);
        assert!(!state.occlusion.is_focused());
        assert_eq!(
            state.pacer.throttle_state(t0 + Duration::from_millis(200)),
            RenderThrottleState::Active
        );
        assert_eq!(
            state.pacer.throttle_state(t0 + Duration::from_millis(500)),
            RenderThrottleState::ThrottledFps(10)
        );

        let t_occ = t0 + Duration::from_millis(600);
        let out = apply(&mut state, &PlatformEvent::Occluded(true), t_occ);
        assert_eq!(out, vec![PlatformEvent::Occluded(true)]);
        assert!(state.occluded);
        assert!(state.occlusion.is_occluded());
        assert_eq!(
            state.pacer.throttle_state(t_occ),
            RenderThrottleState::Suspended
        );
        assert!(!state.pacer.should_render(t_occ));
        assert!(state.pacer.next_wake(t_occ).is_none());

        let t_rec = t_occ + Duration::from_millis(100);
        apply(&mut state, &PlatformEvent::Occluded(false), t_rec);
        apply(&mut state, &PlatformEvent::Focused(true), t_rec);
        assert!(!state.occluded);
        assert!(!state.occlusion.is_occluded());
        assert_eq!(
            state.pacer.throttle_state(t_rec),
            RenderThrottleState::Active
        );
        assert!(state.pacer.should_render(t_rec));

        let t_min = t_rec + Duration::from_millis(50);
        state.pacer.on_present(t_min);
        apply(&mut state, &PlatformEvent::Minimized(true), t_min);
        assert!(state.minimized);
        assert!(state.occlusion.is_minimized());
        assert!(!state.pacer.should_render(t_min));
        assert!(state.pacer.next_wake(t_min).is_none());

        let t_res = t_min + Duration::from_millis(50);
        apply(&mut state, &PlatformEvent::Minimized(false), t_res);
        assert!(!state.minimized);
        assert!(!state.occlusion.is_minimized());
        assert!(state.pacer.should_render(t_res));
    }

    #[test]
    fn win32_xbutton_maps_to_back_and_forward_and_passes_through_apply() {
        assert_eq!(MouseButton::from_win32_xbutton(1), MouseButton::Back);
        assert_eq!(MouseButton::from_win32_xbutton(2), MouseButton::Forward);
        assert_eq!(MouseButton::from_win32_xbutton(3), MouseButton::Other(3));

        let mut state = PlatformState::new(
            &WindowConfig::default(),
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let t = Instant::now();
        let down = PlatformEvent::MouseInput {
            state: ButtonState::Pressed,
            button: MouseButton::Back,
        };
        let up = PlatformEvent::MouseInput {
            state: ButtonState::Released,
            button: MouseButton::Forward,
        };
        assert_eq!(apply(&mut state, &down, t), vec![down]);
        assert_eq!(apply(&mut state, &up, t), vec![up]);
    }

    #[test]
    fn ghost_window_physical_position_scales_logical_size_once() {
        let cfg = WindowConfig::default()
            .ghost()
            .with_size(300, 200)
            .at_physical(400, 250);
        let placement = resolve_window_placement(&cfg, (0, 0, 2560, 1400), 1.5);
        assert_eq!(placement.x, 400);
        assert_eq!(placement.y, 250);
        assert_eq!(placement.width, 450);
        assert_eq!(placement.height, 300);
    }

    #[test]
    fn capture_lost_event_forwards_and_requests_immediate_frame() {
        let mut state = PlatformState::new(
            &WindowConfig::default(),
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let t = Instant::now();
        let out = apply(&mut state, &PlatformEvent::CaptureLost, t);
        assert_eq!(out, vec![PlatformEvent::CaptureLost]);
    }

    #[test]
    fn window_icon_validates_and_selects_best_frame() {
        assert!(WindowIconFrame::new(0, 16, Vec::new()).is_none());
        assert!(WindowIconFrame::new(4, 4, vec![0; 10]).is_none());

        let f32 = WindowIconFrame::new(32, 32, vec![255; 32 * 32 * 4]).expect("32x32 frame");
        let f256 = WindowIconFrame::new(256, 256, vec![128; 256 * 256 * 4]).expect("256x256 frame");
        let icon = WindowIcon::from_frames(vec![f256, f32]);
        assert!(!icon.is_empty());
        assert_eq!(icon.best_frame(16).map(|f| f.width), Some(32));
        assert_eq!(icon.best_frame(32).map(|f| f.width), Some(32));
        assert_eq!(icon.best_frame(64).map(|f| f.width), Some(256));
        assert_eq!(icon.best_frame(512).map(|f| f.width), Some(256));

        let cfg = WindowConfig::default().with_window_icon(icon.clone());
        assert_eq!(cfg.window_icon, Some(icon.clone()));
        assert_eq!(cfg.resolved_window_icon(false), Some(&icon));
        assert_eq!(cfg.resolved_window_icon(true), Some(&icon));

        let dark_icon = WindowIcon::from_rgba(32, 32, vec![16; 32 * 32 * 4]).expect("dark 32x32");
        let themed =
            WindowConfig::default().with_themed_window_icon(icon.clone(), dark_icon.clone());
        assert_eq!(themed.resolved_window_icon(false), Some(&icon));
        assert_eq!(themed.resolved_window_icon(true), Some(&dark_icon));
    }

    #[test]
    fn window_corner_preference_and_borderless_shadow_defaults_and_builders() {
        assert_eq!(
            WindowCornerPreference::default(),
            WindowCornerPreference::Default
        );
        assert_eq!(
            WindowCornerPreference::Default.dwm_corner_preference_raw(),
            0
        );
        assert_eq!(
            WindowCornerPreference::DoNotRound.dwm_corner_preference_raw(),
            1
        );
        assert_eq!(WindowCornerPreference::Round.dwm_corner_preference_raw(), 2);
        assert_eq!(
            WindowCornerPreference::RoundSmall.dwm_corner_preference_raw(),
            3
        );

        let default_cfg = WindowConfig::default();
        assert_eq!(
            default_cfg.corner_preference,
            WindowCornerPreference::Default
        );
        assert!(default_cfg.borderless_shadow);

        let custom = WindowConfig::default()
            .with_corner_preference(WindowCornerPreference::RoundSmall)
            .with_borderless_shadow(false);
        assert_eq!(custom.corner_preference, WindowCornerPreference::RoundSmall);
        assert!(!custom.borderless_shadow);

        let ghost = WindowConfig::default().ghost();
        assert_eq!(ghost.corner_preference, WindowCornerPreference::DoNotRound);
        assert!(!ghost.borderless_shadow);

        let ghost_purpose = WindowConfig::default().ghost_with_purpose(GhostPurpose::DragProxy);
        assert_eq!(
            ghost_purpose.corner_preference,
            WindowCornerPreference::DoNotRound
        );
        assert!(!ghost_purpose.borderless_shadow);
        assert!(!ghost.enable_file_drop);
        assert!(!ghost_purpose.enable_file_drop);
    }

    #[test]
    fn window_config_file_drop_and_a11y_flags_default_enabled_and_support_explicit_toggle() {
        let default_cfg = WindowConfig::default();
        assert!(default_cfg.enable_file_drop);
        assert!(default_cfg.enable_a11y);
        assert!(default_cfg.decorations);

        let toggled = WindowConfig::default()
            .with_file_drop(false)
            .with_a11y(false);
        assert!(!toggled.enable_file_drop);
        assert!(!toggled.enable_a11y);

        let reenabled = toggled.with_file_drop(true).with_a11y(true);
        assert!(reenabled.enable_file_drop);
        assert!(reenabled.enable_a11y);
    }

    #[test]
    fn window_region_rect_defaults_constructors_and_empty_boundaries() {
        let default_rect = WindowRegionRect::default();
        assert_eq!(default_rect, WindowRegionRect::new(0, 0, 0, 0));
        assert!(default_rect.is_empty());

        assert!(WindowRegionRect::new(10, 20, 0, 100).is_empty());
        assert!(WindowRegionRect::new(10, 20, 100, 0).is_empty());
        assert!(WindowRegionRect::new(-50, -30, 0, 0).is_empty());

        let unit = WindowRegionRect::new(0, 0, 1, 1);
        assert!(!unit.is_empty());
        assert_eq!(unit.x, 0);
        assert_eq!(unit.y, 0);
        assert_eq!(unit.width, 1);
        assert_eq!(unit.height, 1);

        let negative_origin = WindowRegionRect::new(-120, -48, 320, 180);
        assert!(!negative_origin.is_empty());
        let copied = negative_origin;
        assert_eq!(copied, negative_origin);

        let extreme = WindowRegionRect::new(i32::MIN, i32::MAX, u32::MAX, 1);
        assert!(!extreme.is_empty());
        assert_eq!(extreme.x, i32::MIN);
        assert_eq!(extreme.y, i32::MAX);
        assert_eq!(extreme.width, u32::MAX);
        assert_eq!(extreme.height, 1);
    }

    #[test]
    fn window_region_point_and_shape_degenerate_vs_valid_partitions() {
        assert_eq!(WindowRegionPoint::default(), WindowRegionPoint::new(0, 0));
        let extreme_pt = WindowRegionPoint::new(i32::MIN, i32::MAX);
        assert_eq!(extreme_pt.x, i32::MIN);
        assert_eq!(extreme_pt.y, i32::MAX);

        assert!(WindowRegionShape::Rect(WindowRegionRect::new(0, 0, 0, 10)).is_empty());
        assert!(WindowRegionShape::Rect(WindowRegionRect::new(0, 0, 10, 0)).is_empty());
        assert!(!WindowRegionShape::Rect(WindowRegionRect::new(-8, 4, 24, 16)).is_empty());

        assert!(WindowRegionShape::Polygon(Vec::new()).is_empty());
        assert!(WindowRegionShape::Polygon(vec![WindowRegionPoint::new(0, 0)]).is_empty());
        assert!(
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(0, 0),
                WindowRegionPoint::new(100, 0),
            ])
            .is_empty()
        );

        let triangle = WindowRegionShape::Polygon(vec![
            WindowRegionPoint::new(0, 0),
            WindowRegionPoint::new(80, 0),
            WindowRegionPoint::new(40, 60),
        ]);
        assert!(!triangle.is_empty());

        let pentagon = WindowRegionShape::Polygon(vec![
            WindowRegionPoint::new(-20, 0),
            WindowRegionPoint::new(40, -10),
            WindowRegionPoint::new(90, 30),
            WindowRegionPoint::new(60, 100),
            WindowRegionPoint::new(-10, 80),
        ]);
        assert!(!pentagon.is_empty());
    }

    #[test]
    fn window_region_builders_and_empty_aggregation_rules() {
        let default_region = WindowRegion::default();
        assert!(default_region.shapes.is_empty());
        assert!(default_region.is_empty());

        let empty_from_rects = WindowRegion::from_rects([]);
        assert!(empty_from_rects.is_empty());

        let all_degenerate_rects = WindowRegion::from_rects([
            WindowRegionRect::new(0, 0, 0, 0),
            WindowRegionRect::new(10, 20, 0, 50),
            WindowRegionRect::new(10, 20, 50, 0),
        ]);
        assert_eq!(all_degenerate_rects.shapes.len(), 3);
        assert!(all_degenerate_rects.is_empty());

        let mixed_rects = WindowRegion::from_rects([
            WindowRegionRect::new(0, 0, 0, 20),
            WindowRegionRect::new(16, 24, 200, 120),
            WindowRegionRect::new(40, 60, 100, 0),
        ]);
        assert!(!mixed_rects.is_empty());
        assert_eq!(
            mixed_rects.shapes,
            vec![
                WindowRegionShape::Rect(WindowRegionRect::new(0, 0, 0, 20)),
                WindowRegionShape::Rect(WindowRegionRect::new(16, 24, 200, 120)),
                WindowRegionShape::Rect(WindowRegionRect::new(40, 60, 100, 0)),
            ]
        );

        let all_degenerate_shapes = WindowRegion::from_shapes([
            WindowRegionShape::Rect(WindowRegionRect::new(5, 5, 0, 10)),
            WindowRegionShape::Polygon(Vec::new()),
            WindowRegionShape::Polygon(vec![WindowRegionPoint::new(1, 2)]),
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(0, 0),
                WindowRegionPoint::new(10, 10),
            ]),
        ]);
        assert_eq!(all_degenerate_shapes.shapes.len(), 4);
        assert!(all_degenerate_shapes.is_empty());

        let mixed_shapes = WindowRegion::from_shapes(vec![
            WindowRegionShape::Rect(WindowRegionRect::new(0, 0, 0, 0)),
            WindowRegionShape::Polygon(vec![WindowRegionPoint::new(1, 1)]),
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(0, 0),
                WindowRegionPoint::new(100, 0),
                WindowRegionPoint::new(50, 80),
            ]),
        ]);
        assert!(!mixed_shapes.is_empty());
        assert_eq!(mixed_shapes.shapes.len(), 3);
    }

    #[test]
    fn apply_forwards_accent_transparency_and_wallpaper_events() {
        let cfg = WindowConfig::default();
        let mut state = PlatformState::new(
            &cfg,
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();
        let accent = PlatformEvent::SystemAccentChanged {
            color: [0x00, 0x78, 0xD4, 0xFF],
        };
        assert_eq!(apply(&mut state, &accent, now), vec![accent]);

        let trans = PlatformEvent::TransparencyChanged { enabled: false };
        assert_eq!(apply(&mut state, &trans, now), vec![trans]);

        let wall = PlatformEvent::WallpaperChanged;
        assert_eq!(apply(&mut state, &wall, now), vec![wall]);

        let locale_fmt = PlatformEvent::LocaleFormatChanged;
        assert_eq!(apply(&mut state, &locale_fmt, now), vec![locale_fmt]);
    }

    #[test]
    fn interactive_boost_excludes_plain_hover_and_tracks_active_inputs() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state.pacer.set_display_refresh_hz(60.0);
        state.pacer.set_animating(false);
        let t0 = Instant::now();
        state.pacer.on_present(t0);

        let t_hover = t0 + std::time::Duration::from_millis(2);
        let _ = apply(
            &mut state,
            &PlatformEvent::CursorMoved { x: 100.0, y: 80.0 },
            t_hover,
        );
        assert!(!state.pacer.is_interactive_boost_active(t_hover));
        assert!(!state.pacer.pending_frame());
        assert!(!state.pacer.should_render(t_hover));

        let t_down = t0 + std::time::Duration::from_millis(3);
        let _ = apply(
            &mut state,
            &PlatformEvent::MouseInput {
                state: ButtonState::Pressed,
                button: MouseButton::Left,
            },
            t_down,
        );
        assert!(state.has_pressed_mouse_button());
        assert!(state.pacer.is_interactive_boost_active(t_down));
        assert!(state.pacer.pending_frame());
        assert_eq!(state.pacer.effective_cap_hz(t_down), None);
        assert!(state.pacer.should_render(t_down));

        let t_drag = t_down + std::time::Duration::from_millis(100);
        let _ = apply(
            &mut state,
            &PlatformEvent::CursorMoved { x: 150.0, y: 90.0 },
            t_drag,
        );
        assert!(state.pacer.is_interactive_boost_active(t_drag));
        assert_eq!(state.pacer.effective_cap_hz(t_drag), None);

        let t_up = t_drag + std::time::Duration::from_millis(10);
        let _ = apply(
            &mut state,
            &PlatformEvent::MouseInput {
                state: ButtonState::Released,
                button: MouseButton::Left,
            },
            t_up,
        );
        assert!(!state.has_pressed_mouse_button());
        state.pacer.on_present(t_up);
        let t_settled = t_up + std::time::Duration::from_millis(160);
        assert!(!state.pacer.is_interactive_boost_active(t_settled));
        assert_eq!(state.pacer.effective_cap_hz(t_settled), Some(60.0));
        assert!(state.pacer.next_deadline(t_settled).is_none());

        state.set_pointer_captured(true);
        let _ = apply(
            &mut state,
            &PlatformEvent::CursorMoved { x: 200.0, y: 120.0 },
            t_settled,
        );
        assert!(state.pacer.is_interactive_boost_active(t_settled));
        let _ = apply(&mut state, &PlatformEvent::CaptureLost, t_settled);
        assert!(!state.pointer_captured);

        let t_wheel = t_settled + std::time::Duration::from_millis(200);
        assert!(!state.pacer.is_interactive_boost_active(t_wheel));
        let _ = apply(
            &mut state,
            &PlatformEvent::MouseWheel {
                delta_x: 0.0,
                delta_y: 1.0,
            },
            t_wheel,
        );
        assert!(state.pacer.is_interactive_boost_active(t_wheel));

        let t_raw = t_wheel + std::time::Duration::from_millis(200);
        assert!(!state.pacer.is_interactive_boost_active(t_raw));
        let _ = apply(
            &mut state,
            &PlatformEvent::PointerRaw { dx: 4.0, dy: -2.0 },
            t_raw,
        );
        assert!(state.pacer.is_interactive_boost_active(t_raw));

        let t_key_repeat = t_raw + std::time::Duration::from_millis(200);
        assert!(!state.pacer.is_interactive_boost_active(t_key_repeat));
        let _ = apply(
            &mut state,
            &PlatformEvent::KeyInput {
                state: ButtonState::Pressed,
                key: PlatformKey::Character("a".to_string()),
                repeat: true,
                scan_code: 0x1e,
                physical_key: None,
            },
            t_key_repeat,
        );
        assert!(
            state.pacer.is_interactive_boost_active(t_key_repeat),
            "key repeat must trigger interactive boost"
        );

        let t_key_release = t_key_repeat + std::time::Duration::from_millis(200);
        assert!(!state.pacer.is_interactive_boost_active(t_key_release));
        let _ = apply(
            &mut state,
            &PlatformEvent::KeyInput {
                state: ButtonState::Released,
                key: PlatformKey::Character("a".to_string()),
                repeat: false,
                scan_code: 0x1e,
                physical_key: None,
            },
            t_key_release,
        );
        assert!(state.pacer.is_interactive_boost_active(t_key_release));

        let t_file_hover = t_key_release + std::time::Duration::from_millis(200);
        assert!(!state.pacer.is_interactive_boost_active(t_file_hover));
        let hover_ev = PlatformEvent::FileHover(PlatformFileDropEvent::new(
            Vec::new(),
            Some((120.0, 90.0)),
            Modifiers::default(),
        ));
        assert_eq!(apply(&mut state, &hover_ev, t_file_hover), vec![hover_ev]);
        assert!(state.pacer.is_interactive_boost_active(t_file_hover));
        assert!(state.pacer.pending_frame());

        let t_file_drop = t_file_hover + std::time::Duration::from_millis(200);
        assert!(!state.pacer.is_interactive_boost_active(t_file_drop));
        let drop_ev = PlatformEvent::FileDrop(PlatformFileDropEvent::new(
            vec![std::path::PathBuf::from("sample.png")],
            Some((120.0, 90.0)),
            Modifiers::default(),
        ));
        assert_eq!(apply(&mut state, &drop_ev, t_file_drop), vec![drop_ev]);
        assert!(state.pacer.is_interactive_boost_active(t_file_drop));
        assert!(state.pacer.pending_frame());
    }

    #[test]
    fn scale_factor_changed_sanitizes_non_finite_and_non_positive_values() {
        let now = Instant::now();
        let mut state = PlatformState::new(
            &WindowConfig::default(),
            Extent::new(800, 600),
            PresentWaitPolicy::default(),
        );
        let ok = apply(&mut state, &PlatformEvent::ScaleFactorChanged(1.5), now);
        assert_eq!(ok, vec![PlatformEvent::ScaleFactorChanged(1.5)]);
        assert!((state.scale_factor - 1.5).abs() < 1e-6);

        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -2.0] {
            let out = apply(&mut state, &PlatformEvent::ScaleFactorChanged(invalid), now);
            assert_eq!(out, vec![PlatformEvent::ScaleFactorChanged(1.5)]);
            assert!((state.scale_factor - 1.5).abs() < 1e-6);
        }
    }

    #[test]
    fn resolve_window_placement_saturates_extreme_work_area_without_overflow() {
        let cfg = WindowConfig {
            width: 800,
            height: 600,
            position: WindowPosition::CenterPrimary,
            ..Default::default()
        };
        let placement =
            resolve_window_placement(&cfg, (i32::MIN, i32::MIN, i32::MAX, i32::MAX), f64::NAN);
        assert_eq!(placement.width, 800);
        assert_eq!(placement.height, 600);
    }

    #[test]
    fn platform_state_surface_exposed_is_one_shot() {
        let mut state = PlatformState::new(
            &WindowConfig::default(),
            Extent::new(800, 600),
            PresentWaitPolicy::default(),
        );
        assert!(!state.take_surface_exposed());
        state.mark_surface_exposed();
        assert!(state.take_surface_exposed());
        assert!(!state.take_surface_exposed());
    }

    #[test]
    fn window_config_owner_defaults_to_none_and_supports_builder() {
        let default_cfg = WindowConfig::default();
        assert_eq!(default_cfg.owner, None);

        let owner_id = crate::windows::WindowId(0xDEAD_BEEF);
        let owned_cfg = WindowConfig::default().with_owner(Some(owner_id));
        assert_eq!(owned_cfg.owner, Some(owner_id));

        let cleared_cfg = owned_cfg.with_owner(None);
        assert_eq!(cleared_cfg.owner, None);
    }
}
