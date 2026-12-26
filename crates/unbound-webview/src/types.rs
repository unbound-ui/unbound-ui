use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::capture_policy::CaptureReadbackPolicy;
use crate::error::WebViewError;
use crate::validation::MAX_VIEWPORT_DIMENSION;

pub type WebViewWakeCallback = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebViewRenderMode {
    #[default]
    EmbeddedTexture,
    ChildWindow,
}

impl WebViewRenderMode {
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::EmbeddedTexture => Self::ChildWindow,
            Self::ChildWindow => Self::EmbeddedTexture,
        }
    }
}

impl fmt::Display for WebViewRenderMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmbeddedTexture => f.write_str("embedded_texture"),
            Self::ChildWindow => f.write_str("child_window"),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WebViewCapabilities {
    pub supports_embedded_texture: bool,
    pub supports_child_window: bool,
    pub supports_live_hotswap: bool,
    pub supports_suspend: bool,
}

impl WebViewCapabilities {
    #[must_use]
    pub const fn none() -> Self {
        Self {
            supports_embedded_texture: false,
            supports_child_window: false,
            supports_live_hotswap: false,
            supports_suspend: false,
        }
    }

    #[must_use]
    pub const fn full() -> Self {
        Self {
            supports_embedded_texture: true,
            supports_child_window: true,
            supports_live_hotswap: true,
            supports_suspend: true,
        }
    }

    #[must_use]
    pub const fn supports_mode(&self, mode: WebViewRenderMode) -> bool {
        match mode {
            WebViewRenderMode::EmbeddedTexture => self.supports_embedded_texture,
            WebViewRenderMode::ChildWindow => self.supports_child_window,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum WebViewRuntimeAvailability {
    Ready { browser_version: String },
    MissingRuntime,
    UnsupportedPlatform,
}

impl WebViewRuntimeAvailability {
    #[must_use]
    pub const fn is_ready(&self) -> bool {
        matches!(self, Self::Ready { .. })
    }

    #[must_use]
    pub fn browser_version(&self) -> Option<&str> {
        match self {
            Self::Ready { browser_version } => Some(browser_version.as_str()),
            Self::MissingRuntime | Self::UnsupportedPlatform => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WebViewViewport {
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
}

impl WebViewViewport {
    #[must_use]
    pub const fn new(width: u32, height: u32, scale_factor: f32) -> Self {
        Self {
            width,
            height,
            scale_factor,
        }
    }

    #[must_use]
    pub fn from_logical(logical_width: f32, logical_height: f32, scale_factor: f32) -> Self {
        let effective_scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        let to_physical = |logical: f32| -> u32 {
            if !logical.is_finite() || logical <= 0.0 {
                1
            } else {
                let px = (f64::from(logical) * f64::from(effective_scale)).round();
                px.clamp(1.0, f64::from(u32::MAX)) as u32
            }
        };
        Self {
            width: to_physical(logical_width),
            height: to_physical(logical_height),
            scale_factor,
        }
    }

    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.width <= MAX_VIEWPORT_DIMENSION
            && self.height <= MAX_VIEWPORT_DIMENSION
            && (self.width as usize)
                .checked_mul(self.height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
                .is_some()
            && self.scale_factor.is_finite()
            && self.scale_factor > 0.0
    }
}

impl Default for WebViewViewport {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            scale_factor: 1.0,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebViewHostResourceAccessKind {
    Deny,
    #[default]
    Allow,
    DenyCors,
}

#[derive(Clone)]
pub struct WebViewCreateOptions {
    pub initial_url: Option<String>,
    pub initial_mode: WebViewRenderMode,
    pub viewport: WebViewViewport,
    pub is_private: bool,
    pub profile_dir: Option<PathBuf>,
    pub default_muted: bool,
    pub capture_readback_policy: CaptureReadbackPolicy,
    pub on_wake: Option<WebViewWakeCallback>,
}

impl fmt::Debug for WebViewCreateOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebViewCreateOptions")
            .field("initial_url", &self.initial_url)
            .field("initial_mode", &self.initial_mode)
            .field("viewport", &self.viewport)
            .field("is_private", &self.is_private)
            .field("profile_dir", &self.profile_dir)
            .field("default_muted", &self.default_muted)
            .field("capture_readback_policy", &self.capture_readback_policy)
            .field("on_wake", &self.on_wake.as_ref().map(|_| "<callback>"))
            .finish()
    }
}

impl PartialEq for WebViewCreateOptions {
    fn eq(&self, other: &Self) -> bool {
        self.initial_url == other.initial_url
            && self.initial_mode == other.initial_mode
            && self.viewport == other.viewport
            && self.is_private == other.is_private
            && self.profile_dir == other.profile_dir
            && self.default_muted == other.default_muted
            && self.capture_readback_policy == other.capture_readback_policy
            && self.on_wake.is_some() == other.on_wake.is_some()
    }
}

impl Default for WebViewCreateOptions {
    fn default() -> Self {
        Self {
            initial_url: None,
            initial_mode: WebViewRenderMode::EmbeddedTexture,
            viewport: WebViewViewport::default(),
            is_private: false,
            profile_dir: None,
            default_muted: true,
            capture_readback_policy: CaptureReadbackPolicy::AlwaysRgba8,
            on_wake: None,
        }
    }
}

impl WebViewCreateOptions {
    #[must_use]
    pub fn with_initial_url(mut self, url: impl Into<String>) -> Self {
        self.initial_url = Some(url.into());
        self
    }

    #[must_use]
    pub const fn with_initial_mode(mut self, mode: WebViewRenderMode) -> Self {
        self.initial_mode = mode;
        self
    }

    #[must_use]
    pub const fn with_viewport(mut self, viewport: WebViewViewport) -> Self {
        self.viewport = viewport;
        self
    }

    #[must_use]
    pub const fn with_private(mut self, is_private: bool) -> Self {
        self.is_private = is_private;
        self
    }

    #[must_use]
    pub fn with_profile_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.profile_dir = Some(dir.into());
        self
    }

    #[must_use]
    pub const fn with_default_muted(mut self, muted: bool) -> Self {
        self.default_muted = muted;
        self
    }

    #[must_use]
    pub const fn with_capture_readback_policy(mut self, policy: CaptureReadbackPolicy) -> Self {
        self.capture_readback_policy = policy;
        self
    }

    #[must_use]
    pub fn with_on_wake<F>(mut self, on_wake: F) -> Self
    where
        F: Fn() + Send + Sync + 'static,
    {
        self.on_wake = Some(Arc::new(on_wake));
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebViewLifecycleState {
    Creating,
    Active,
    Suspended,
    CircuitBroken,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebViewMouseButton {
    Left,
    Right,
    Middle,
    XButton1,
    XButton2,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WebViewModifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WebViewMouseEvent {
    Move {
        x: f32,
        y: f32,
        modifiers: WebViewModifiers,
    },
    ButtonDown {
        button: WebViewMouseButton,
        x: f32,
        y: f32,
        modifiers: WebViewModifiers,
    },
    ButtonUp {
        button: WebViewMouseButton,
        x: f32,
        y: f32,
        modifiers: WebViewModifiers,
    },
    Wheel {
        delta_x: f32,
        delta_y: f32,
        x: f32,
        y: f32,
        modifiers: WebViewModifiers,
    },
    Leave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebViewKeyEvent {
    KeyDown {
        virtual_key: u16,
        scan_code: u16,
        is_repeat: bool,
        modifiers: WebViewModifiers,
    },
    KeyUp {
        virtual_key: u16,
        scan_code: u16,
        modifiers: WebViewModifiers,
    },
    Char {
        character: char,
        modifiers: WebViewModifiers,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebViewFrame {
    pub width: u32,
    pub height: u32,
    pub generation: u64,
    pub pixels_rgba8: Vec<u8>,
}

impl WebViewFrame {
    #[must_use]
    pub const fn expected_byte_len(&self) -> usize {
        (self.width as usize)
            .saturating_mul(self.height as usize)
            .saturating_mul(4)
    }

    #[must_use]
    pub fn is_valid(&self) -> bool {
        if self.width == 0 || self.height == 0 {
            return false;
        }
        (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .is_some_and(|expected| self.pixels_rgba8.len() == expected)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebViewPreviewPng {
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

impl WebViewPreviewPng {
    pub const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

    #[must_use]
    pub fn has_png_signature(&self) -> bool {
        self.bytes.starts_with(&Self::PNG_SIGNATURE)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessFailureKind {
    BrowserProcessExited,
    RenderProcessExited,
    RenderProcessUnresponsive,
    GpuProcessExited,
    FrameRenderProcessExited,
    Unknown,
}

impl fmt::Display for ProcessFailureKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BrowserProcessExited => f.write_str("browser_process_exited"),
            Self::RenderProcessExited => f.write_str("render_process_exited"),
            Self::RenderProcessUnresponsive => f.write_str("render_process_unresponsive"),
            Self::GpuProcessExited => f.write_str("gpu_process_exited"),
            Self::FrameRenderProcessExited => f.write_str("frame_render_process_exited"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebViewEvent {
    HostReady,
    HostCreationFailed {
        reason: String,
    },
    NavigationStarted {
        url: String,
    },
    NavigationCompleted {
        url: String,
        is_success: bool,
        http_status: Option<u16>,
        web_error_status: Option<u32>,
    },
    TitleChanged {
        title: String,
    },
    NewWindowRequested {
        url: String,
    },
    RenderModeChanged {
        from: WebViewRenderMode,
        to: WebViewRenderMode,
        preserved_state: bool,
    },
    RenderModeSwitchRolledBack {
        from: WebViewRenderMode,
        attempted: WebViewRenderMode,
        reason: String,
    },
    SuspendStateChanged {
        suspended: bool,
    },
    SuspendCompleted {
        result: Result<bool, WebViewError>,
    },
    PreviewPngCaptured {
        result: Result<WebViewPreviewPng, WebViewError>,
    },
    CaptureDegraded {
        reason: String,
    },
    AudioMuteChanged {
        muted: bool,
    },
    ProcessFailed {
        kind: ProcessFailureKind,
        consecutive_failures: u32,
        recovered: bool,
    },
    CircuitBreakerTripped {
        kind: ProcessFailureKind,
        consecutive_failures: u32,
    },
    FocusEscapeRequested {
        backwards: bool,
    },
}

#[must_use]
pub const fn classify_focus_escape_key(
    virtual_key: u32,
    key_down: bool,
    shift: bool,
    ctrl: bool,
    alt: bool,
    lifecycle_state: WebViewLifecycleState,
) -> Option<bool> {
    const VK_F6: u32 = 0x75;
    if !matches!(lifecycle_state, WebViewLifecycleState::Active) {
        return None;
    }
    if !key_down || virtual_key != VK_F6 || ctrl || alt {
        return None;
    }
    Some(shift)
}

#[cfg(test)]
mod tests {
    use super::{WebViewLifecycleState, WebViewViewport, classify_focus_escape_key};

    #[test]
    fn viewport_from_logical_scales_to_physical_pixels_and_clamps_minimum() {
        let vp = WebViewViewport::from_logical(800.0, 600.0, 1.5);
        assert_eq!(vp.width, 1200);
        assert_eq!(vp.height, 900);
        assert!((vp.scale_factor - 1.5).abs() < f32::EPSILON);
        assert!(vp.is_valid());

        let tiny = WebViewViewport::from_logical(0.2, 0.0, 1.0);
        assert_eq!(tiny.width, 1);
        assert_eq!(tiny.height, 1);
        assert!(tiny.is_valid());

        let invalid_scale = WebViewViewport::from_logical(400.0, 300.0, 0.0);
        assert!(!invalid_scale.is_valid());
    }

    #[test]
    fn classify_focus_escape_key_matches_only_plain_f6_in_active_state() {
        const VK_F6: u32 = 0x75;
        const VK_TAB: u32 = 0x09;

        assert_eq!(
            classify_focus_escape_key(
                VK_F6,
                true,
                false,
                false,
                false,
                WebViewLifecycleState::Active
            ),
            Some(false)
        );
        assert_eq!(
            classify_focus_escape_key(
                VK_F6,
                true,
                true,
                false,
                false,
                WebViewLifecycleState::Active
            ),
            Some(true)
        );
        assert_eq!(
            classify_focus_escape_key(
                VK_TAB,
                true,
                false,
                false,
                false,
                WebViewLifecycleState::Active
            ),
            None
        );
        assert_eq!(
            classify_focus_escape_key(
                VK_F6,
                false,
                false,
                false,
                false,
                WebViewLifecycleState::Active
            ),
            None
        );
        assert_eq!(
            classify_focus_escape_key(
                VK_F6,
                true,
                false,
                true,
                false,
                WebViewLifecycleState::Active
            ),
            None
        );
        assert_eq!(
            classify_focus_escape_key(
                VK_F6,
                true,
                false,
                false,
                true,
                WebViewLifecycleState::Active
            ),
            None
        );
        for inactive in [
            WebViewLifecycleState::Creating,
            WebViewLifecycleState::Suspended,
            WebViewLifecycleState::CircuitBroken,
            WebViewLifecycleState::Closed,
        ] {
            assert_eq!(
                classify_focus_escape_key(VK_F6, true, false, false, false, inactive),
                None
            );
            assert_eq!(
                classify_focus_escape_key(VK_F6, true, true, false, false, inactive),
                None
            );
        }
    }
}
