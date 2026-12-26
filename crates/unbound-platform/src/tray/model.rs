use std::sync::Arc;

use super::menu::TrayMenuModel;
use crate::ScreenRect;
use crate::heartbeat::{MainLoopHeartbeatSnapshot, MainLoopPhase};

pub const DEFAULT_HEARTBEAT_TIMEOUT_MS: u64 = 3_000;

pub const DEFAULT_CUSTOM_MENU_TIMEOUT_MS: u64 = 200;

pub type RescueCallback = Arc<dyn Fn() + Send + Sync + 'static>;

pub type TrayWaker = Arc<dyn Fn() + Send + Sync + 'static>;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TrayId(pub u64);

impl TrayId {
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl From<u64> for TrayId {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TrayMenuId(pub u32);

impl TrayMenuId {
    #[must_use]
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl From<u32> for TrayMenuId {
    fn from(value: u32) -> Self {
        Self(value)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TrayMenuRequestId(pub u64);

impl TrayMenuRequestId {
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl From<u64> for TrayMenuRequestId {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrayStatus {
    #[default]
    Active,
    Passive,
    NeedsAttention,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayRgbaFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl TrayRgbaFrame {
    #[must_use]
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self {
            width,
            height,
            rgba,
        }
    }

    #[must_use]
    pub fn is_valid(&self) -> bool {
        if self.width == 0 || self.height == 0 {
            return false;
        }
        let Some(expected) = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
        else {
            return false;
        };
        self.rgba.len() == expected
    }
}

#[must_use]
pub fn rgba_to_argb32_be(rgba: &[u8]) -> Vec<u8> {
    let pixel_count = rgba.len() / 4;
    let mut out = Vec::with_capacity(pixel_count * 4);
    for px in rgba.chunks_exact(4) {
        out.push(px[3]);
        out.push(px[0]);
        out.push(px[1]);
        out.push(px[2]);
    }
    out
}

#[must_use]
pub fn select_best_frame(frames: &[TrayRgbaFrame], target_px: u32) -> Option<&TrayRgbaFrame> {
    let mut best_ge: Option<(&TrayRgbaFrame, u32)> = None;
    let mut best_lt: Option<(&TrayRgbaFrame, u32)> = None;

    for frame in frames.iter().filter(|f| f.is_valid()) {
        let edge = frame.width.max(frame.height);
        if edge >= target_px {
            let delta = edge - target_px;
            let replace = best_ge.is_none_or(|(_, best_delta)| delta < best_delta);
            if replace {
                best_ge = Some((frame, delta));
            }
        } else {
            let replace = best_lt.is_none_or(|(_, best_edge)| edge > best_edge);
            if replace {
                best_lt = Some((frame, edge));
            }
        }
    }

    best_ge.map(|(f, _)| f).or_else(|| best_lt.map(|(f, _)| f))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TrayIconSource {
    #[default]
    AppDefault,
    ThemeName {
        name: String,
        is_template: bool,
    },
    Rgba {
        frames: Vec<TrayRgbaFrame>,
        is_template: bool,
    },
}

impl TrayIconSource {
    #[must_use]
    pub const fn app_default() -> Self {
        Self::AppDefault
    }

    #[must_use]
    pub fn theme_name(name: impl Into<String>) -> Self {
        Self::ThemeName {
            name: name.into(),
            is_template: false,
        }
    }

    #[must_use]
    pub fn rgba(frames: Vec<TrayRgbaFrame>) -> Self {
        Self::Rgba {
            frames,
            is_template: false,
        }
    }

    #[must_use]
    pub fn single_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self::Rgba {
            frames: vec![TrayRgbaFrame::new(width, height, rgba)],
            is_template: false,
        }
    }

    #[must_use]
    pub fn with_template(self, is_template: bool) -> Self {
        match self {
            Self::AppDefault => Self::AppDefault,
            Self::ThemeName { name, .. } => Self::ThemeName { name, is_template },
            Self::Rgba { frames, .. } => Self::Rgba {
                frames,
                is_template,
            },
        }
    }

    #[must_use]
    pub const fn is_template(&self) -> bool {
        match self {
            Self::AppDefault => false,
            Self::ThemeName { is_template, .. } | Self::Rgba { is_template, .. } => *is_template,
        }
    }

    #[must_use]
    pub fn is_valid(&self) -> bool {
        match self {
            Self::AppDefault => true,
            Self::ThemeName { name, .. } => !name.trim().is_empty(),
            Self::Rgba { frames, .. } => {
                !frames.is_empty() && frames.iter().all(TrayRgbaFrame::is_valid)
            }
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrayActivationPolicy {
    #[default]
    LeftActivateRightMenu,
    MenuOnly,
}

#[must_use]
pub const fn resolve_activation_event(
    id: TrayId,
    policy: TrayActivationPolicy,
    host_supports_separate_activate: bool,
) -> TrayEvent {
    match (policy, host_supports_separate_activate) {
        (TrayActivationPolicy::LeftActivateRightMenu, true) => TrayEvent::Activated { id },
        (TrayActivationPolicy::MenuOnly, _)
        | (TrayActivationPolicy::LeftActivateRightMenu, false) => {
            TrayEvent::ContextMenuRequested { id }
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrayMenuPresentationPolicy {
    #[default]
    CustomWithNativeFallback,
    NativeOnly,
}

#[must_use]
pub const fn resolve_menu_presentation_policy(
    policy: TrayMenuPresentationPolicy,
    supports_custom_menu: bool,
) -> TrayMenuPresentationPolicy {
    match (policy, supports_custom_menu) {
        (TrayMenuPresentationPolicy::CustomWithNativeFallback, true) => {
            TrayMenuPresentationPolicy::CustomWithNativeFallback
        }
        (TrayMenuPresentationPolicy::NativeOnly, _)
        | (TrayMenuPresentationPolicy::CustomWithNativeFallback, false) => {
            TrayMenuPresentationPolicy::NativeOnly
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TrayMenuAnchor {
    pub icon_rect: Option<ScreenRect>,
    pub cursor_pos: (i32, i32),
    pub work_area: Option<ScreenRect>,
    pub scale_factor: f32,
}

impl Default for TrayMenuAnchor {
    fn default() -> Self {
        Self {
            icon_rect: None,
            cursor_pos: (0, 0),
            work_area: None,
            scale_factor: 1.0,
        }
    }
}

impl TrayMenuAnchor {
    #[must_use]
    pub const fn new(cursor_pos: (i32, i32)) -> Self {
        Self {
            icon_rect: None,
            cursor_pos,
            work_area: None,
            scale_factor: 1.0,
        }
    }

    #[must_use]
    pub const fn with_icon_rect(mut self, icon_rect: ScreenRect) -> Self {
        self.icon_rect = Some(icon_rect);
        self
    }

    #[must_use]
    pub const fn with_cursor_pos(mut self, cursor_pos: (i32, i32)) -> Self {
        self.cursor_pos = cursor_pos;
        self
    }

    #[must_use]
    pub const fn with_work_area(mut self, work_area: ScreenRect) -> Self {
        self.work_area = Some(work_area);
        self
    }

    #[must_use]
    pub const fn with_scale_factor(mut self, scale_factor: f32) -> Self {
        self.scale_factor = scale_factor;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrayCustomMenuRequest {
    pub tray_id: TrayId,
    pub request_id: TrayMenuRequestId,
    pub anchor: TrayMenuAnchor,
    pub menu: TrayMenuModel,
    pub theme: TrayThemeMode,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrayMenuClaimState {
    #[default]
    Idle,
    Pending {
        request_id: TrayMenuRequestId,
        deadline_ms: u64,
    },
    ClaimedByCustom(TrayMenuRequestId),
    FallbackToNative(TrayMenuRequestId),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TrayMenuClaimTracker {
    next_id: u64,
    state: TrayMenuClaimState,
}

impl Default for TrayMenuClaimTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl TrayMenuClaimTracker {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_id: 1,
            state: TrayMenuClaimState::Idle,
        }
    }

    pub fn begin_request(&mut self, now_ms: u64, timeout_ms: u64) -> TrayMenuRequestId {
        let request_id = TrayMenuRequestId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let deadline_ms = now_ms.saturating_add(timeout_ms);
        self.state = TrayMenuClaimState::Pending {
            request_id,
            deadline_ms,
        };
        request_id
    }

    pub fn claim(&mut self, request_id: TrayMenuRequestId) -> bool {
        if matches!(
            self.state,
            TrayMenuClaimState::Pending {
                request_id: current,
                ..
            } if current == request_id
        ) {
            self.state = TrayMenuClaimState::ClaimedByCustom(request_id);
            true
        } else {
            false
        }
    }

    pub fn reject(&mut self, request_id: TrayMenuRequestId) -> bool {
        if matches!(
            self.state,
            TrayMenuClaimState::Pending {
                request_id: current,
                ..
            } if current == request_id
        ) {
            self.state = TrayMenuClaimState::FallbackToNative(request_id);
            true
        } else {
            false
        }
    }

    pub fn expire_if_due(&mut self, request_id: TrayMenuRequestId, now_ms: u64) -> bool {
        if let TrayMenuClaimState::Pending {
            request_id: current,
            deadline_ms,
        } = self.state
        {
            if current == request_id && now_ms >= deadline_ms {
                self.state = TrayMenuClaimState::FallbackToNative(request_id);
                return true;
            }
        }
        false
    }

    pub fn expire_any_due(&mut self, now_ms: u64) -> Option<TrayMenuRequestId> {
        if let TrayMenuClaimState::Pending {
            request_id,
            deadline_ms,
        } = self.state
        {
            if now_ms >= deadline_ms {
                self.state = TrayMenuClaimState::FallbackToNative(request_id);
                return Some(request_id);
            }
        }
        None
    }

    pub fn cancel_pending(&mut self) {
        if matches!(self.state, TrayMenuClaimState::Pending { .. }) {
            self.state = TrayMenuClaimState::Idle;
        }
    }

    #[must_use]
    pub const fn state(&self) -> TrayMenuClaimState {
        self.state
    }

    #[must_use]
    pub const fn pending_request_id(&self) -> Option<TrayMenuRequestId> {
        match self.state {
            TrayMenuClaimState::Pending { request_id, .. } => Some(request_id),
            TrayMenuClaimState::Idle
            | TrayMenuClaimState::ClaimedByCustom(_)
            | TrayMenuClaimState::FallbackToNative(_) => None,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TrayMenuDispatchKind {
    ImmediateNativeRescue,
    ImmediateNativeNormal,
    RequestCustom,
    Empty,
}

#[must_use]
pub const fn decide_menu_dispatch(
    stalled: bool,
    policy: TrayMenuPresentationPolicy,
    supports_custom_menu: bool,
    normal_menu_empty: bool,
    rescue_menu_empty: bool,
) -> TrayMenuDispatchKind {
    if stalled && !rescue_menu_empty {
        return TrayMenuDispatchKind::ImmediateNativeRescue;
    }
    if normal_menu_empty {
        return TrayMenuDispatchKind::Empty;
    }
    match resolve_menu_presentation_policy(policy, supports_custom_menu) {
        TrayMenuPresentationPolicy::CustomWithNativeFallback => TrayMenuDispatchKind::RequestCustom,
        TrayMenuPresentationPolicy::NativeOnly => TrayMenuDispatchKind::ImmediateNativeNormal,
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrayThemeMode {
    #[default]
    System,
    Light,
    Dark,
    HighContrast,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TrayEvent {
    Activated { id: TrayId },
    SecondaryActivated { id: TrayId },
    DoubleClicked { id: TrayId },
    ContextMenuRequested { id: TrayId },
    MenuCommand { id: TrayId, menu_id: TrayMenuId },
    Reattached { id: TrayId },
}

impl TrayEvent {
    #[must_use]
    pub const fn tray_id(&self) -> TrayId {
        match *self {
            Self::Activated { id }
            | Self::SecondaryActivated { id }
            | Self::DoubleClicked { id }
            | Self::ContextMenuRequested { id }
            | Self::MenuCommand { id, .. }
            | Self::Reattached { id } => id,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayConfig {
    pub tooltip: String,
    pub icon: TrayIconSource,
    pub status: TrayStatus,
    pub visible: bool,
    pub menu: TrayMenuModel,
    pub rescue_menu: TrayMenuModel,
    pub activation_policy: TrayActivationPolicy,
    pub theme: TrayThemeMode,
    pub heartbeat_timeout_ms: u64,
    pub menu_presentation_policy: TrayMenuPresentationPolicy,
    pub custom_menu_timeout_ms: u64,
}

impl Default for TrayConfig {
    fn default() -> Self {
        Self {
            tooltip: String::new(),
            icon: TrayIconSource::AppDefault,
            status: TrayStatus::Active,
            visible: true,
            menu: TrayMenuModel::default(),
            rescue_menu: TrayMenuModel::default(),
            activation_policy: TrayActivationPolicy::LeftActivateRightMenu,
            theme: TrayThemeMode::System,
            heartbeat_timeout_ms: DEFAULT_HEARTBEAT_TIMEOUT_MS,
            menu_presentation_policy: TrayMenuPresentationPolicy::CustomWithNativeFallback,
            custom_menu_timeout_ms: DEFAULT_CUSTOM_MENU_TIMEOUT_MS,
        }
    }
}

impl TrayConfig {
    #[must_use]
    pub fn new(tooltip: impl Into<String>) -> Self {
        Self {
            tooltip: tooltip.into(),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_icon(mut self, icon: TrayIconSource) -> Self {
        self.icon = icon;
        self
    }

    #[must_use]
    pub const fn with_status(mut self, status: TrayStatus) -> Self {
        self.status = status;
        self
    }

    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    #[must_use]
    pub fn with_menu(mut self, menu: TrayMenuModel) -> Self {
        self.menu = menu;
        self
    }

    #[must_use]
    pub fn with_rescue_menu(mut self, rescue_menu: TrayMenuModel) -> Self {
        self.rescue_menu = rescue_menu;
        self
    }

    #[must_use]
    pub const fn with_activation_policy(mut self, policy: TrayActivationPolicy) -> Self {
        self.activation_policy = policy;
        self
    }

    #[must_use]
    pub const fn with_theme(mut self, theme: TrayThemeMode) -> Self {
        self.theme = theme;
        self
    }

    #[must_use]
    pub const fn with_heartbeat_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.heartbeat_timeout_ms = timeout_ms;
        self
    }

    #[must_use]
    pub const fn with_menu_presentation_policy(
        mut self,
        policy: TrayMenuPresentationPolicy,
    ) -> Self {
        self.menu_presentation_policy = policy;
        self
    }

    #[must_use]
    pub const fn with_custom_menu_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.custom_menu_timeout_ms = timeout_ms;
        self
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TrayHeartbeatState {
    timeout_ms: u64,
    last_heartbeat_ms: Option<u64>,
    forced_stalled: Option<bool>,
}

impl Default for TrayHeartbeatState {
    fn default() -> Self {
        Self::new(DEFAULT_HEARTBEAT_TIMEOUT_MS)
    }
}

impl TrayHeartbeatState {
    #[must_use]
    pub const fn new(timeout_ms: u64) -> Self {
        Self {
            timeout_ms,
            last_heartbeat_ms: None,
            forced_stalled: None,
        }
    }

    #[must_use]
    pub const fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }

    pub fn set_timeout_ms(&mut self, timeout_ms: u64) {
        self.timeout_ms = timeout_ms;
    }

    pub fn record_heartbeat(&mut self, now_ms: u64) {
        self.last_heartbeat_ms = Some(now_ms);
    }

    #[must_use]
    pub const fn last_heartbeat_ms(&self) -> Option<u64> {
        self.last_heartbeat_ms
    }

    pub fn set_forced_stalled(&mut self, forced: Option<bool>) {
        self.forced_stalled = forced;
    }

    #[must_use]
    pub const fn forced_stalled(&self) -> Option<bool> {
        self.forced_stalled
    }

    #[must_use]
    pub fn is_stalled(&self, now_ms: u64) -> bool {
        if let Some(forced) = self.forced_stalled {
            return forced;
        }
        self.last_heartbeat_ms
            .is_some_and(|last| now_ms.saturating_sub(last) >= self.timeout_ms)
    }
}

#[must_use]
pub fn resolve_effective_stalled(
    heartbeat: &TrayHeartbeatState,
    now_ms: u64,
    main_loop_snap: MainLoopHeartbeatSnapshot,
    main_loop_now_ms: u64,
) -> bool {
    if let Some(forced) = heartbeat.forced_stalled() {
        return forced;
    }
    if main_loop_snap.seq > 0 {
        return match main_loop_snap.phase {
            MainLoopPhase::IdleSleep | MainLoopPhase::ModalLoop => false,
            MainLoopPhase::EventDispatch
            | MainLoopPhase::Rendering
            | MainLoopPhase::GpuRecovery => {
                main_loop_now_ms.saturating_sub(main_loop_snap.entered_at_ms)
                    >= heartbeat.timeout_ms()
            }
        };
    }
    heartbeat.is_stalled(now_ms)
}
