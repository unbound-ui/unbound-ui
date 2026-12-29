use std::time::{Duration, Instant};

pub use unbound_app::AppContext;
pub use unbound_app::capability::{
    CapabilityError, CapabilityExposure, CapabilityHandler, CapabilityProvider, CapabilityRegistry,
    CapabilityResult, CapabilityRisk, CapabilitySpec, ExecutionMode, InvocationActor,
    InvocationContext,
};
use unbound_app::console_capture::{ConsoleCaptureConfig, install_console_capture};
#[cfg(feature = "control-plane")]
pub use unbound_app::control_plane::ControlPlaneConfig;
#[cfg(feature = "control-plane")]
use unbound_app::control_plane::{
    ControlPlaneGateway, FacadeControlHost, ResizeOutcome, ResizeRequest, WindowSummary,
};
use unbound_app::icon::AppIcon;
use unbound_app::scale_osd::{MANAGED_SCALE_OSD_KEY, ScaleOsdConfig, ScaleOsdFrame};
pub use unbound_app::splash::WakeHandle;
use unbound_app::splash::{SplashConfig, SplashController, SplashFrame, StartupHandle};
use unbound_app::{AppEvent, Application, DirtyFlags, EventOutcome, LayoutQuery, ViewBuilder};
pub use unbound_app::{
    AppHealthSnapshot, AppVersionInfo, BuiltinLifecycleCapabilityProvider,
    CAPABILITY_APP_CAPABILITIES, CAPABILITY_APP_GRACEFUL_EXIT, CAPABILITY_APP_HEALTH,
    CAPABILITY_APP_VERSION, CAPABILITY_PROTOCOL_VERSION, CapabilityRegistrar, CommandRisk,
    ControlCommandSpec, ControlPlanePolicy, ControlPlaneTransport, CustomControlInfo,
    GracefulExitDecision, ViewportPassFactory, builtin_lifecycle_capability_specs,
};
#[cfg(test)]
use unbound_app::{BackdropInputs, BackdropPlan, BackdropSelection, BackdropSource, MaterialKind};
use unbound_app::{DEFAULT_BACKDROP_STRENGTH, sanitize_backdrop_strength};
use unbound_devtools::DevToolsPolicy;
use unbound_gpu::CustomViewportPass;
#[cfg(test)]
use unbound_gpu::swapchain::{CompositeAlphaMode, PresentConfig};
use unbound_icons::IconAtlas;
use unbound_math::{Rect, Vec2};
use unbound_platform::FramePacingConfig;
use unbound_platform::backend::PlatformWindow;
use unbound_platform::window::{
    Modifiers, PlatformKey, SurfaceAlpha, WindowConfig, WindowCornerPreference,
};
use unbound_platform::{WindowBackdropMaterial, system_prefers_dark_mode};
use unbound_theme::ThemeKind;
use unbound_widgets::title_bar::{
    TITLE_BAR_CAPTION_WIDTH, TITLE_BAR_HEIGHT, TITLE_BAR_MIN_DRAG_WIDTH, TitleBarBackdropMode,
    TitleBarHeight, WindowCaptionButtons,
};

use crate::canvas::UiCanvas;
use crate::text::TextSystem;

pub const DEFAULT_TITLE_BAR_HEIGHT: f32 = TITLE_BAR_HEIGHT;
const TITLE_BAR_ICON_SIZE: f32 = 16.0;
const TITLE_BAR_LEFT_PADDING: f32 = 12.0;
pub const CONTROL_INSPECT_COMMAND: &str = "app.control.inspect";
pub const CONTROL_ACTION_COMMAND: &str = "app.control.action";
pub const CONTROL_INDICATOR_TTL: Duration = Duration::from_secs(3);
#[cfg(feature = "control-plane")]
const MAIN_WINDOW_ID: u64 = 1;

#[must_use]
pub fn is_control_indicator_visible(
    enabled: bool,
    last_activity: Option<Instant>,
    now: Instant,
) -> bool {
    if !enabled {
        return false;
    }
    last_activity.is_some_and(|at| now.saturating_duration_since(at) < CONTROL_INDICATOR_TTL)
}

pub use unbound_settings_core::BackdropPreference;

#[must_use]
pub(crate) const fn backdrop_to_window_material(
    preference: BackdropPreference,
) -> Option<WindowBackdropMaterial> {
    match preference {
        BackdropPreference::Mica => Some(WindowBackdropMaterial::Mica),
        BackdropPreference::Tabbed => Some(WindowBackdropMaterial::Tabbed),
        BackdropPreference::Acrylic => Some(WindowBackdropMaterial::Acrylic),
        BackdropPreference::System => Some(WindowBackdropMaterial::System),
        BackdropPreference::Transparent => Some(WindowBackdropMaterial::Transparent),
        BackdropPreference::None => None,
    }
}

pub use unbound_theme::ThemePreference;

#[must_use]
const fn resolve_theme_preference(
    preference: ThemePreference,
    system_dark: Option<bool>,
    fallback: ThemeKind,
) -> ThemeKind {
    match preference {
        ThemePreference::System => match system_dark {
            Some(dark) => preference.resolve(dark),
            None => fallback,
        },
        ThemePreference::Dark | ThemePreference::Light | ThemePreference::HighContrast => {
            preference.resolve(false)
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TitleBarConfig {
    pub enabled: bool,
    pub height: TitleBarHeight,
    pub show_icon: bool,
    pub subtitle: Option<String>,
    pub show_minimize: bool,
    pub show_maximize: bool,
    pub show_close: bool,
    pub show_bottom_divider: bool,
    pub backdrop_mode: TitleBarBackdropMode,
}

impl Default for TitleBarConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl TitleBarConfig {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            enabled: true,
            height: TitleBarHeight::Compact,
            show_icon: true,
            subtitle: None,
            show_minimize: true,
            show_maximize: true,
            show_close: true,
            show_bottom_divider: false,
            backdrop_mode: TitleBarBackdropMode::Transparent,
        }
    }

    #[must_use]
    pub const fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[must_use]
    pub const fn height(mut self, height: TitleBarHeight) -> Self {
        self.height = height;
        self
    }

    #[must_use]
    pub const fn show_icon(mut self, show: bool) -> Self {
        self.show_icon = show;
        self
    }

    #[must_use]
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    #[must_use]
    pub const fn show_minimize(mut self, show: bool) -> Self {
        self.show_minimize = show;
        self
    }

    #[must_use]
    pub const fn show_maximize(mut self, show: bool) -> Self {
        self.show_maximize = show;
        self
    }

    #[must_use]
    pub const fn show_close(mut self, show: bool) -> Self {
        self.show_close = show;
        self
    }

    #[must_use]
    pub const fn show_bottom_divider(mut self, show: bool) -> Self {
        self.show_bottom_divider = show;
        self
    }

    #[must_use]
    pub const fn transparent_background(mut self, transparent: bool) -> Self {
        self.backdrop_mode = if transparent {
            TitleBarBackdropMode::Transparent
        } else {
            TitleBarBackdropMode::SolidSurface
        };
        self
    }

    #[must_use]
    pub const fn backdrop_mode(mut self, mode: TitleBarBackdropMode) -> Self {
        self.backdrop_mode = mode;
        self
    }

    #[must_use]
    pub fn resolved_height(&self) -> f32 {
        if self.enabled { self.height.px() } else { 0.0 }
    }

    #[must_use]
    pub fn resolved_caption_buttons_width(&self) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        WindowCaptionButtons::new()
            .height(self.height.px())
            .show_minimize(self.show_minimize)
            .show_maximize(self.show_maximize)
            .show_close(self.show_close)
            .total_width()
    }

    #[must_use]
    pub const fn resolve_transparent(&self, backdrop_active: bool) -> bool {
        match self.backdrop_mode {
            TitleBarBackdropMode::Auto => backdrop_active,
            TitleBarBackdropMode::Transparent => true,
            TitleBarBackdropMode::SolidSurface => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub min_width: u32,
    pub min_height: u32,
    pub initial_theme: ThemeKind,
    pub theme_preference: ThemePreference,
    pub backdrop: BackdropPreference,
    pub backdrop_strength: f32,
    pub custom_title_bar: bool,
    pub icon: Option<AppIcon>,
    pub show_title_bar_icon: bool,
    pub title_bar: TitleBarConfig,
    pub splash: SplashConfig,
    pub corner_preference: WindowCornerPreference,
    pub borderless_shadow: bool,
    pub control_plane_policy: ControlPlanePolicy,
    pub control_plane_app_name: Option<String>,
    pub app_version: Option<String>,
    pub control_plane_transport: ControlPlaneTransport,
    pub show_control_indicator: bool,
    pub console_capture: Option<ConsoleCaptureConfig>,
    pub devtools_policy: DevToolsPolicy,
    pub context_menu_screenshot_policy: unbound_app::ContextMenuScreenshotPolicy,
    pub scale_osd: ScaleOsdConfig,
    pub frame_pacing: FramePacingConfig,
    pub theme_editor_bridge: Option<unbound_app::theme_editor_window::ThemeEditorBridge>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            title: String::from("Unbound UI App"),
            width: 1120,
            height: 720,
            min_width: 640,
            min_height: 420,
            initial_theme: ThemeKind::Dark,
            theme_preference: ThemePreference::System,
            backdrop: BackdropPreference::Mica,
            backdrop_strength: DEFAULT_BACKDROP_STRENGTH,
            custom_title_bar: true,
            icon: None,
            show_title_bar_icon: true,
            title_bar: TitleBarConfig::default(),
            splash: SplashConfig::default(),
            corner_preference: WindowCornerPreference::Default,
            borderless_shadow: true,
            control_plane_policy: ControlPlanePolicy::Enabled,
            control_plane_app_name: None,
            app_version: None,
            control_plane_transport: ControlPlaneTransport::LocalIpc,
            show_control_indicator: true,
            console_capture: None,
            devtools_policy: DevToolsPolicy::Enabled,
            context_menu_screenshot_policy: unbound_app::ContextMenuScreenshotPolicy::default(),
            scale_osd: ScaleOsdConfig::default(),
            frame_pacing: FramePacingConfig::default(),
            theme_editor_bridge: None,
        }
    }
}

impl AppConfig {
    #[must_use]
    pub const fn with_frame_pacing(mut self, frame_pacing: FramePacingConfig) -> Self {
        self.frame_pacing = frame_pacing;
        self
    }

    #[must_use]
    pub fn with_theme_editor_bridge(
        mut self,
        bridge: unbound_app::theme_editor_window::ThemeEditorBridge,
    ) -> Self {
        self.theme_editor_bridge = Some(bridge);
        self
    }

    #[must_use]
    pub fn with_app_version(mut self, version: impl Into<String>) -> Self {
        let trimmed = version.into().trim().to_owned();
        self.app_version = (!trimmed.is_empty()).then_some(trimmed);
        self
    }

    #[must_use]
    pub const fn with_backdrop(mut self, backdrop: BackdropPreference) -> Self {
        self.backdrop = backdrop;
        self
    }

    #[must_use]
    pub fn with_backdrop_strength(mut self, strength: f32) -> Self {
        self.backdrop_strength = sanitize_backdrop_strength(strength);
        self
    }

    #[must_use]
    pub fn effective_backdrop_strength(&self) -> f32 {
        sanitize_backdrop_strength(self.backdrop_strength)
    }

    #[must_use]
    pub fn with_title_bar(mut self, title_bar: TitleBarConfig) -> Self {
        self.custom_title_bar = title_bar.enabled;
        self.show_title_bar_icon = title_bar.show_icon;
        self.title_bar = title_bar;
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
    pub const fn with_control_plane_policy(mut self, policy: ControlPlanePolicy) -> Self {
        self.control_plane_policy = policy;
        self
    }

    #[must_use]
    pub const fn disable_control_plane(mut self) -> Self {
        self.control_plane_policy = ControlPlanePolicy::Disabled;
        self
    }

    #[must_use]
    pub fn with_control_plane_app_name(mut self, name: impl Into<String>) -> Self {
        self.control_plane_app_name = Some(name.into());
        self
    }

    #[must_use]
    pub const fn with_control_plane_transport(mut self, transport: ControlPlaneTransport) -> Self {
        self.control_plane_transport = transport;
        self
    }

    #[must_use]
    pub const fn with_control_indicator(mut self, show: bool) -> Self {
        self.show_control_indicator = show;
        self
    }

    #[must_use]
    pub fn with_console_capture(mut self, config: ConsoleCaptureConfig) -> Self {
        self.console_capture = Some(config);
        self
    }

    #[must_use]
    pub fn with_default_console_capture(mut self) -> Self {
        self.console_capture = Some(ConsoleCaptureConfig::default());
        self
    }

    #[must_use]
    pub const fn with_devtools_policy(mut self, policy: DevToolsPolicy) -> Self {
        self.devtools_policy = policy;
        self
    }

    #[must_use]
    pub const fn with_context_menu_screenshot_policy(
        mut self,
        policy: unbound_app::ContextMenuScreenshotPolicy,
    ) -> Self {
        self.context_menu_screenshot_policy = policy;
        self
    }

    #[must_use]
    pub const fn with_scale_osd(mut self, scale_osd: ScaleOsdConfig) -> Self {
        self.scale_osd = scale_osd;
        self
    }

    #[must_use]
    pub fn disable_scale_osd(mut self) -> Self {
        self.scale_osd = ScaleOsdConfig::disabled();
        self
    }
}

pub trait UnboundApp {
    fn title(&self) -> &str;

    fn subtitle(&self) -> &str {
        ""
    }

    fn attach_wakeup(&mut self, _wake: WakeHandle) {}

    fn attach_startup(&mut self, _handle: StartupHandle) {}

    fn startup_ready(&self) -> bool {
        true
    }

    fn on_startup_timeout(&mut self, _ctx: &mut AppContext) {}

    fn draw_splash(
        &mut self,
        _ctx: &AppContext,
        _frame: &SplashFrame,
        _canvas: &mut UiCanvas<'_>,
    ) -> bool {
        false
    }

    fn draw_scale_osd(
        &mut self,
        _ctx: &AppContext,
        _frame: &ScaleOsdFrame,
        _canvas: &mut UiCanvas<'_>,
    ) -> bool {
        false
    }

    fn draw(&mut self, ctx: &AppContext, canvas: &mut UiCanvas<'_>);

    fn on_click(&mut self, _ctx: &mut AppContext, _x: f32, _y: f32) {}

    fn on_pointer_move(&mut self, _ctx: &mut AppContext, _x: f32, _y: f32) {}

    fn on_wheel(&mut self, _ctx: &mut AppContext, _delta_x: f32, _delta_y: f32) {}

    fn on_key(
        &mut self,
        _ctx: &mut AppContext,
        _key: &PlatformKey,
        _modifiers: Modifiers,
        _repeat: bool,
    ) {
    }

    fn poll_updates(&mut self, _ctx: &mut AppContext) {}

    fn app_version(&self) -> Option<&str> {
        None
    }

    fn capabilities(&self) -> Vec<CapabilitySpec> {
        Vec::new()
    }

    fn register_capabilities(&self, _registrar: &mut CapabilityRegistrar) {}

    fn on_capability(
        &mut self,
        method: &str,
        params: serde_json::Value,
        _ctx: &InvocationContext,
        _app_ctx: &mut AppContext,
    ) -> CapabilityResult {
        self.on_control_command(method, params).map_err(|err| {
            if err.starts_with("unknown ") {
                CapabilityError::not_found(err, Some(method.to_owned()))
            } else {
                CapabilityError::invalid_input(err)
            }
        })
    }

    fn on_graceful_exit(&mut self, _ctx: &mut AppContext) -> GracefulExitDecision {
        GracefulExitDecision::Allow
    }

    fn on_app_exit(&mut self, _ctx: &mut AppContext) {}

    fn on_health_check(&self, _ctx: &AppContext) -> Option<serde_json::Value> {
        None
    }

    fn control_commands(&self) -> Vec<ControlCommandSpec> {
        Vec::new()
    }

    fn on_control_command(
        &mut self,
        method: &str,
        _params: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        Err(format!("unknown control command: {method}"))
    }

    fn inspect_controls(&self) -> Vec<CustomControlInfo> {
        Vec::new()
    }

    fn on_custom_control_action(
        &mut self,
        control_id: &str,
        action: &str,
        _params: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        Err(format!(
            "unknown custom control action: {control_id}.{action}"
        ))
    }

    fn register_viewport_pass_factory(&mut self, _registrar: &mut ViewportPassRegistrar) {}
}

#[derive(Default)]
pub struct ViewportPassRegistrar {
    factories: Vec<ViewportPassFactory>,
}

impl core::fmt::Debug for ViewportPassRegistrar {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ViewportPassRegistrar")
            .field("count", &self.factories.len())
            .finish()
    }
}

impl ViewportPassRegistrar {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &mut self,
        factory: impl Fn() -> Box<dyn CustomViewportPass> + Send + Sync + 'static,
    ) {
        self.factories.push(Box::new(factory));
    }

    #[must_use]
    pub fn into_factories(self) -> Vec<ViewportPassFactory> {
        self.factories
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.factories.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.factories.is_empty()
    }
}

#[must_use]
pub fn collect_app_viewport_pass_factories<A: UnboundApp>(app: &mut A) -> Vec<ViewportPassFactory> {
    let mut registrar = ViewportPassRegistrar::new();
    app.register_viewport_pass_factory(&mut registrar);
    registrar.into_factories()
}

#[must_use]
pub fn collect_app_control_commands<A: UnboundApp>(app: &A) -> Vec<ControlCommandSpec> {
    let mut commands = vec![
        ControlCommandSpec {
            name: CONTROL_INSPECT_COMMAND.to_owned(),
            description: "Inspect custom controls exposed by the application".to_owned(),
            risk: CommandRisk::ReadOnly,
            params_schema: serde_json::json!({
                "type": "object",
                "properties": {}
            }),
        },
        ControlCommandSpec {
            name: CONTROL_ACTION_COMMAND.to_owned(),
            description: "Invoke a semantic action on a custom control exposed by the application"
                .to_owned(),
            risk: CommandRisk::Mutating,
            params_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "control_id": { "type": "string", "description": "Target custom control ID" },
                    "action": { "type": "string", "description": "Semantic action name" },
                    "params": { "description": "Optional JSON action parameters" }
                },
                "required": ["control_id", "action"]
            }),
        },
    ];
    for spec in app.control_commands() {
        if let Some(existing) = commands.iter_mut().find(|c| c.name == spec.name) {
            *existing = spec;
        } else {
            commands.push(spec);
        }
    }
    commands
}

pub fn dispatch_app_control_command<A: UnboundApp>(
    app: &mut A,
    method: &str,
    mut params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    match method {
        CONTROL_INSPECT_COMMAND => serde_json::to_value(app.inspect_controls())
            .map_err(|err| format!("failed to serialize custom controls: {err}")),
        CONTROL_ACTION_COMMAND => {
            let action_params = params
                .as_object_mut()
                .and_then(|map| map.remove("params"))
                .unwrap_or(serde_json::Value::Null);
            let control_id = params
                .get("control_id")
                .or_else(|| params.get("controlId"))
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    String::from(
                        "app.control.action requires non-empty `control_id` (or `controlId`)",
                    )
                })?;
            let action = params
                .get("action")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| String::from("app.control.action requires non-empty `action`"))?;
            app.on_custom_control_action(control_id, action, action_params)
        }
        _ => app.on_control_command(method, params),
    }
}

#[must_use]
pub fn collect_app_capabilities<A: UnboundApp>(app: &A) -> CapabilityRegistrar {
    let mut registrar = CapabilityRegistrar::new();
    for cmd in collect_app_control_commands(app) {
        registrar.register_control_command(cmd);
    }
    for spec in app.capabilities() {
        registrar.register_spec(spec);
    }
    app.register_capabilities(&mut registrar);
    registrar
}

pub fn dispatch_app_capability<A: UnboundApp>(
    app: &mut A,
    method: &str,
    params: serde_json::Value,
    ctx: &InvocationContext,
    app_ctx: &mut AppContext,
) -> CapabilityResult {
    match method {
        CONTROL_INSPECT_COMMAND | CONTROL_ACTION_COMMAND => {
            dispatch_app_control_command(app, method, params)
                .map_err(CapabilityError::invalid_input)
        }
        _ => app.on_capability(method, params, ctx, app_ctx),
    }
}

const MAX_WINDOW_TITLE_BYTES: usize = 512;

fn sanitize_window_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_WINDOW_TITLE_BYTES));
    for ch in raw.chars() {
        if ch.is_control() {
            continue;
        }
        if out.len().saturating_add(ch.len_utf8()) > MAX_WINDOW_TITLE_BYTES {
            break;
        }
        out.push(ch);
    }
    out
}

fn sanitize_window_dimensions(
    width: u32,
    height: u32,
    min_width: u32,
    min_height: u32,
) -> (u32, u32, u32, u32) {
    let w = width.max(1);
    let h = height.max(1);
    let min_w = min_width.min(w);
    let min_h = min_height.min(h);
    (w, h, min_w, min_h)
}

fn sanitize_scale_factor(scale: f32) -> Option<f32> {
    if scale.is_finite() && scale > 0.0 {
        Some(scale.clamp(0.25, 16.0))
    } else {
        None
    }
}

#[cfg(any(feature = "control-plane", test))]
fn parse_env_bool_flag(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed == "1" || trimmed.eq_ignore_ascii_case("true")
}

#[cfg(any(feature = "control-plane", test))]
fn sanitize_app_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if ch == '_' {
            if !out.is_empty() {
                out.push('_');
                prev_dash = false;
            }
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches(|c| c == '-' || c == '_').to_owned()
}

#[cfg(any(feature = "control-plane", test))]
fn derive_control_plane_app_name(explicit: Option<&str>, title: &str) -> String {
    if let Some(name) = explicit {
        let slug = sanitize_app_slug(name);
        if !slug.is_empty() {
            return slug;
        }
    }
    let title_slug = sanitize_app_slug(title);
    if !title_slug.is_empty() {
        return title_slug;
    }
    if let Some(exe_slug) = std::env::current_exe()
        .ok()
        .and_then(|p| {
            p.file_stem()
                .and_then(|s| s.to_str())
                .map(sanitize_app_slug)
        })
        .filter(|s| !s.is_empty())
    {
        return exe_slug;
    }
    String::from("unbound-ui-app")
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TitleBarRegions {
    pub bar: Rect,
    pub drag: Rect,
    pub icon: Option<Rect>,
    pub min_btn: Rect,
    pub max_btn: Rect,
    pub close_btn: Rect,
}

impl TitleBarRegions {
    #[must_use]
    pub fn compute(width: f32, height: f32) -> Self {
        Self::compute_with_icon(width, height, true)
    }

    #[must_use]
    pub fn compute_with_icon(width: f32, height: f32, show_icon: bool) -> Self {
        Self::compute_with_buttons(width, height, show_icon, true, true, true)
    }

    #[must_use]
    pub fn compute_for_config(width: f32, config: &TitleBarConfig, splash_showing: bool) -> Self {
        Self::compute_with_buttons(
            width,
            config.height.px(),
            config.show_icon && !splash_showing,
            config.show_minimize,
            config.show_maximize,
            config.show_close,
        )
    }

    #[must_use]
    pub fn compute_with_buttons(
        width: f32,
        height: f32,
        show_icon: bool,
        show_minimize: bool,
        show_maximize: bool,
        show_close: bool,
    ) -> Self {
        let w = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        let h = if height.is_finite() {
            height.max(24.0)
        } else {
            24.0
        };
        let bar = Rect::new(0.0, 0.0, w, h);

        let btn_w = TITLE_BAR_CAPTION_WIDTH;
        let mut cursor_x = w;
        let close_btn = if show_close {
            let bx = (cursor_x - btn_w).max(0.0);
            let bw = (cursor_x - bx).max(0.0);
            cursor_x = bx;
            Rect::new(bx, 0.0, bw, h)
        } else {
            Rect::new(cursor_x, 0.0, 0.0, h)
        };
        let max_btn = if show_maximize {
            let bx = (cursor_x - btn_w).max(0.0);
            let bw = (cursor_x - bx).max(0.0);
            cursor_x = bx;
            Rect::new(bx, 0.0, bw, h)
        } else {
            Rect::new(cursor_x, 0.0, 0.0, h)
        };
        let min_btn = if show_minimize {
            let bx = (cursor_x - btn_w).max(0.0);
            let bw = (cursor_x - bx).max(0.0);
            cursor_x = bx;
            Rect::new(bx, 0.0, bw, h)
        } else {
            Rect::new(cursor_x, 0.0, 0.0, h)
        };

        let caption_total = (w - cursor_x).max(0.0);
        let drag_w = (w - caption_total)
            .max(TITLE_BAR_MIN_DRAG_WIDTH.min(w))
            .min(w);
        let drag = Rect::new(0.0, 0.0, drag_w, h);

        let icon = if show_icon && drag_w >= TITLE_BAR_LEFT_PADDING + TITLE_BAR_ICON_SIZE + 8.0 {
            Some(Rect::new(
                TITLE_BAR_LEFT_PADDING,
                ((h - TITLE_BAR_ICON_SIZE) * 0.5).max(0.0),
                TITLE_BAR_ICON_SIZE,
                TITLE_BAR_ICON_SIZE,
            ))
        } else {
            None
        };

        Self {
            bar,
            drag,
            icon,
            min_btn,
            max_btn,
            close_btn,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleBarHit {
    Minimize,
    ToggleMaximize,
    Close,
    Drag,
}

impl TitleBarHit {
    #[must_use]
    pub const fn is_caption_button(self) -> bool {
        matches!(self, Self::Minimize | Self::ToggleMaximize | Self::Close)
    }
}

#[must_use]
pub fn hit_test_title_bar(regions: TitleBarRegions, x: f32, y: f32) -> Option<TitleBarHit> {
    if !contains(regions.bar, x, y) {
        return None;
    }
    if contains(regions.close_btn, x, y) {
        Some(TitleBarHit::Close)
    } else if contains(regions.max_btn, x, y) {
        Some(TitleBarHit::ToggleMaximize)
    } else if contains(regions.min_btn, x, y) {
        Some(TitleBarHit::Minimize)
    } else {
        Some(TitleBarHit::Drag)
    }
}

fn contains(r: Rect, x: f32, y: f32) -> bool {
    r.size.x > 0.0
        && r.size.y > 0.0
        && x >= r.origin.x
        && x < r.origin.x + r.size.x
        && y >= r.origin.y
        && y < r.origin.y + r.size.y
}

#[cfg(test)]
#[must_use]
fn resolve_facade_backdrop_clear_alpha(
    channel_applied: bool,
    transparency_enabled: bool,
    theme: ThemeKind,
    strength: f32,
    window_active: bool,
) -> (f32, bool) {
    resolve_facade_backdrop_clear_alpha_for_build(
        channel_applied,
        transparency_enabled,
        theme,
        strength,
        window_active,
        unbound_platform::windows_build(),
    )
}

#[cfg(test)]
#[must_use]
fn resolve_facade_backdrop_clear_alpha_for_build(
    channel_applied: bool,
    transparency_enabled: bool,
    theme: ThemeKind,
    strength: f32,
    window_active: bool,
    windows_build: Option<u32>,
) -> (f32, bool) {
    let active_native_channel =
        channel_applied && transparency_enabled && theme != ThemeKind::HighContrast;
    let selection = if active_native_channel {
        BackdropSelection::new(MaterialKind::Mica, BackdropSource::Native)
    } else {
        BackdropSelection::new(MaterialKind::None, BackdropSource::Auto)
    };
    let plan = BackdropPlan::derive(BackdropInputs {
        selection,
        windows_build,
        premultiplied_alpha_supported: active_native_channel,
        strength,
        window_active,
        ..BackdropInputs::default()
    });
    (plan.clear_alpha, plan.root_background_transparent)
}

#[cfg(test)]
fn upgrade_present_for_backdrop(
    present: &mut PresentConfig,
    supports_premul: bool,
    wants_backdrop: bool,
) -> bool {
    if supports_premul
        && wants_backdrop
        && present.composite_alpha != CompositeAlphaMode::PreMultiplied
    {
        *present = present.with_composite_alpha(CompositeAlphaMode::PreMultiplied);
        true
    } else {
        false
    }
}

fn run_app_headless<A: UnboundApp>(
    config: AppConfig,
    mut app: A,
    launch: unbound_app::LaunchOptions,
) -> Result<(), String> {
    if launch.offscreen && !launch.is_service() {
        return Err(
            "unbound-ui Facade run_app does not support --offscreen Vulkan rendering yet; use unbound_app::run_multi_window_with_host_config or omit --offscreen"
                .to_owned(),
        );
    }

    let resolved_theme = resolve_theme_preference(
        config.theme_preference,
        system_prefers_dark_mode(),
        config.initial_theme,
    );
    let mut title_bar = config.title_bar;
    if !config.custom_title_bar {
        title_bar.enabled = false;
    }
    if !config.show_title_bar_icon {
        title_bar.show_icon = false;
    }
    let title_bar_height = title_bar.resolved_height();
    let caption_buttons_width = title_bar.resolved_caption_buttons_width();
    let (raw_w, raw_h) = launch.resolve_viewport(config.width, config.height);
    let (width, height, _, _) = sanitize_window_dimensions(raw_w, raw_h, 0, 0);
    let sanitized_title = sanitize_window_title(&config.title);

    #[cfg(feature = "control-plane")]
    let ctl_cfg = {
        let runtime_dir = std::env::var("UNBOUND_RUNTIME_DIR")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from);
        ControlPlaneConfig {
            policy: config.control_plane_policy,
            transport: config.control_plane_transport,
            no_auth: false,
            app_name: derive_control_plane_app_name(
                config.control_plane_app_name.as_deref(),
                &config.title,
            ),
            runtime_dir,
            headless: true,
            offscreen: false,
            allow_test_injectors: true,
        }
        .apply_launch_options(launch)
    };

    if launch.is_service() {
        #[cfg(feature = "control-plane")]
        {
            let commands = collect_app_control_commands(&app);
            return unbound_app::control_plane::run_headless_service_host(
                ctl_cfg, commands, None, None,
            )
            .map_err(|err| format!("headless service host failed: {err}"));
        }
        #[cfg(not(feature = "control-plane"))]
        {
            return Err("headless service host requires the `control-plane` feature".to_owned());
        }
    }

    let wake = WakeHandle::new();
    let startup_handle = StartupHandle::new(wake.clone());
    app.attach_wakeup(wake.clone());
    app.attach_startup(startup_handle);

    let mut ctx = AppContext::new(Vec2::new(width as f32, height as f32));
    ctx.theme = resolved_theme;
    ctx.active_title_bar_height = title_bar_height;
    ctx.active_caption_buttons_width = caption_buttons_width;
    ctx.set_backdrop(backdrop_to_window_material(config.backdrop));
    ctx.set_backdrop_strength(sanitize_backdrop_strength(config.backdrop_strength));
    ctx.set_scale_osd_config(config.scale_osd);
    ctx.set_frame_pacing_config(config.frame_pacing);
    ctx.set_motion_policy(unbound_app::MotionPolicy::reduced());
    ctx.set_devtools_policy(config.devtools_policy);
    ctx.set_context_menu_screenshot_policy(config.context_menu_screenshot_policy);
    ctx.invalidate();
    let mut text = TextSystem::new();
    let mut icon_atlas = IconAtlas::new();

    if launch.is_smoke() {
        for frame_idx in 1..=2u64 {
            app.poll_updates(&mut ctx);
            icon_atlas.begin_frame(frame_idx);
            text.begin_frame(frame_idx);
            let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, ctx.os_scale)
                .with_high_contrast(ctx.theme == ThemeKind::HighContrast)
                .with_surface_context(ctx.surface_context());
            app.draw(&ctx, &mut canvas);
        }
        return Ok(());
    }

    #[cfg(feature = "control-plane")]
    {
        struct HeadlessFacadeHost<'a, A: UnboundApp> {
            app: &'a mut A,
            ctx: &'a mut AppContext,
            gateway: &'a ControlPlaneGateway,
            title: &'a str,
            app_name: &'a str,
            app_version: Option<&'a str>,
            frame_count: u64,
            exit_requested: &'a mut bool,
        }

        impl<A: UnboundApp> FacadeControlHost for HeadlessFacadeHost<'_, A> {
            fn viewport_logical(&self) -> [f32; 2] {
                [self.ctx.viewport.x, self.ctx.viewport.y]
            }

            fn viewport_physical(&self) -> [u32; 2] {
                [
                    (self.ctx.viewport.x * self.ctx.os_scale).round().max(1.0) as u32,
                    (self.ctx.viewport.y * self.ctx.os_scale).round().max(1.0) as u32,
                ]
            }

            fn scale_factor(&self) -> f32 {
                self.ctx.os_scale
            }

            fn cursor_position(&self) -> [f32; 2] {
                [self.ctx.pointer.x, self.ctx.pointer.y]
            }

            fn call_extension(
                &mut self,
                method: &str,
                params: serde_json::Value,
            ) -> Result<serde_json::Value, String> {
                let result = dispatch_app_control_command(self.app, method, params)?;
                if method != CONTROL_INSPECT_COMMAND {
                    self.ctx.invalidate();
                }
                Ok(result)
            }

            fn call_capability(
                &mut self,
                method: &str,
                params: serde_json::Value,
                ctx: &InvocationContext,
            ) -> CapabilityResult {
                match method {
                    CAPABILITY_APP_VERSION => {
                        let version = self
                            .app
                            .app_version()
                            .or(self.app_version)
                            .unwrap_or(env!("CARGO_PKG_VERSION"));
                        let info = AppVersionInfo::new(self.app_name, version);
                        serde_json::to_value(info).map_err(|err| {
                            CapabilityError::internal(format!(
                                "failed to serialize app version info: {err}"
                            ))
                        })
                    }
                    CAPABILITY_APP_HEALTH => {
                        let custom = self.app.on_health_check(self.ctx);
                        let snap = AppHealthSnapshot::ok(0, self.frame_count, 1, true, custom);
                        serde_json::to_value(snap).map_err(|err| {
                            CapabilityError::internal(format!(
                                "failed to serialize app health snapshot: {err}"
                            ))
                        })
                    }
                    CAPABILITY_APP_GRACEFUL_EXIT => {
                        let reason = params
                            .get("reason")
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_owned);
                        match self.app.on_graceful_exit(self.ctx) {
                            GracefulExitDecision::Allow => {
                                *self.exit_requested = true;
                                Ok(serde_json::json!({
                                    "accepted": true,
                                    "exiting": true,
                                    "reason": reason,
                                }))
                            }
                            GracefulExitDecision::Deny(err) => Err(err),
                        }
                    }
                    _ => {
                        let result =
                            dispatch_app_capability(self.app, method, params, ctx, self.ctx)?;
                        if method != CONTROL_INSPECT_COMMAND {
                            self.ctx.invalidate();
                        }
                        Ok(result)
                    }
                }
            }

            fn resize(&mut self, request: ResizeRequest) -> Result<ResizeOutcome, String> {
                let next_w = request.width.max(1);
                let next_h = request.height.max(1);
                if let Some(scale) = request.scale_factor.and_then(sanitize_scale_factor) {
                    self.ctx.os_scale = scale;
                }
                self.ctx.viewport = Vec2::new(next_w as f32, next_h as f32);
                self.ctx.invalidate();
                let phys_w = (next_w as f32 * self.ctx.os_scale).round().max(1.0) as u32;
                let phys_h = (next_h as f32 * self.ctx.os_scale).round().max(1.0) as u32;
                self.gateway.update_window(WindowSummary {
                    id: MAIN_WINDOW_ID,
                    title: self.title.to_owned(),
                    is_main: true,
                    is_focused: self.ctx.window_focused,
                    width: phys_w,
                    height: phys_h,
                });
                Ok(ResizeOutcome {
                    ok: true,
                    logical_size: [next_w as f32, next_h as f32],
                    physical_size: [phys_w, phys_h],
                    scale_factor: self.ctx.os_scale,
                    settled_frames: 0,
                })
            }

            fn hover_raw(&mut self, x: f32, y: f32) {
                self.ctx.pointer = Vec2::new(x, y);
                self.app.on_pointer_move(self.ctx, x, y);
            }
        }

        unbound_app::control_plane::install_graceful_shutdown_handler();
        let app_name = ctl_cfg.app_name.clone();
        let gateway = ControlPlaneGateway::start(ctl_cfg)
            .map_err(|err| format!("failed to start headless control plane gateway: {err}"))?;
        gateway.register_custom_commands(collect_app_control_commands(&app));
        let _ = gateway.apply_capability_registrar(collect_app_capabilities(&app));
        let handle = gateway.register_window(WindowSummary {
            id: MAIN_WINDOW_ID,
            title: sanitized_title.clone(),
            is_main: true,
            is_focused: true,
            width,
            height,
        });

        let mut frame_idx = 0u64;
        let mut exit_requested = false;
        while !exit_requested && !unbound_app::control_plane::is_shutdown_requested(None) {
            let mut step_repro = Vec::new();
            {
                let mut facade = HeadlessFacadeHost {
                    app: &mut app,
                    ctx: &mut ctx,
                    gateway: &gateway,
                    title: &sanitized_title,
                    app_name: &app_name,
                    app_version: config.app_version.as_deref(),
                    frame_count: frame_idx,
                    exit_requested: &mut exit_requested,
                };
                let _ = handle.drain_facade(MAIN_WINDOW_ID, &mut facade, Some(&mut step_repro));
            }
            gateway.record_repro_steps(step_repro);
            if exit_requested {
                break;
            }
            app.poll_updates(&mut ctx);
            if ctx.take_pending_dirty() {
                frame_idx = frame_idx.saturating_add(1);
                icon_atlas.begin_frame(frame_idx);
                text.begin_frame(frame_idx);
                let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, ctx.os_scale)
                    .with_high_contrast(ctx.theme == ThemeKind::HighContrast)
                    .with_surface_context(ctx.surface_context());
                app.draw(&ctx, &mut canvas);
            }
            std::thread::sleep(Duration::from_millis(16));
        }

        app.on_app_exit(&mut ctx);
        drop(gateway);
        Ok(())
    }

    #[cfg(not(feature = "control-plane"))]
    {
        Err("headless UI host requires the `control-plane` feature".to_owned())
    }
}

pub fn run_app<A: UnboundApp>(mut config: AppConfig, app: A) -> Result<(), String> {
    unbound_app::crash::install_ffi_panic_flight_observer();
    if let Some(capture_cfg) = config.console_capture.take() {
        let _ = install_console_capture(capture_cfg);
    }

    let launch = unbound_app::launch_options();
    if launch.is_headless() {
        return run_app_headless(config, app, launch);
    }
    let resolved_icon = config
        .icon
        .clone()
        .unwrap_or_else(AppIcon::framework_default);
    let resolved_theme = resolve_theme_preference(
        config.theme_preference,
        system_prefers_dark_mode(),
        config.initial_theme,
    );
    let wants_backdrop = backdrop_to_window_material(config.backdrop);

    if !config.custom_title_bar {
        config.title_bar.enabled = false;
    }
    if !config.show_title_bar_icon {
        config.title_bar.show_icon = false;
    }
    let runner_title_bar = unbound_app::window_runner::TitleBarConfig {
        enabled: config.title_bar.enabled,
        height: config.title_bar.height.px(),
        show_icon: config.title_bar.show_icon,
        show_minimize: config.title_bar.show_minimize,
        show_maximize: config.title_bar.show_maximize,
        show_close: config.title_bar.show_close,
    };
    let sanitized_title = sanitize_window_title(&config.title);
    let (win_width, win_height, win_min_width, win_min_height) = sanitize_window_dimensions(
        config.width,
        config.height,
        config.min_width,
        config.min_height,
    );

    #[cfg(feature = "control-plane")]
    let control_plane_cfg = {
        let no_auth = cfg!(debug_assertions)
            && std::env::var("UNBOUND_CTL_NO_AUTH").is_ok_and(|v| parse_env_bool_flag(&v));
        let offscreen = std::env::var("UNBOUND_OFFSCREEN").is_ok_and(|v| parse_env_bool_flag(&v));
        let enable_http = std::env::var("UNBOUND_CTL_HTTP").is_ok_and(|v| parse_env_bool_flag(&v));
        let transport = if enable_http {
            match config.control_plane_transport {
                ControlPlaneTransport::LoopbackHttp => ControlPlaneTransport::LoopbackHttp,
                ControlPlaneTransport::LocalIpc | ControlPlaneTransport::Dual => {
                    ControlPlaneTransport::Dual
                }
            }
        } else {
            config.control_plane_transport
        };
        let runtime_dir = std::env::var("UNBOUND_RUNTIME_DIR")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from);
        ControlPlaneConfig {
            policy: config.control_plane_policy,
            transport,
            no_auth,
            app_name: derive_control_plane_app_name(
                config.control_plane_app_name.as_deref(),
                &config.title,
            ),
            runtime_dir,
            headless: false,
            offscreen,
            allow_test_injectors: cfg!(debug_assertions),
        }
    };

    let mut win_cfg = resolved_icon.apply_to_window_config_for_theme(
        WindowConfig {
            title: sanitized_title.clone(),
            width: win_width,
            height: win_height,
            resizable: true,
            decorations: !runner_title_bar.enabled,
            min_width: win_min_width,
            min_height: win_min_height,
            visible: true,
            surface_alpha: if wants_backdrop.is_some() {
                SurfaceAlpha::PreMultiplied
            } else {
                SurfaceAlpha::Opaque
            },
            backdrop: wants_backdrop,
            frame_pacing: config.frame_pacing,
            corner_preference: config.corner_preference,
            borderless_shadow: config.borderless_shadow,
            ..Default::default()
        },
        resolved_theme == ThemeKind::Dark,
    );
    let warmup = unbound_app::prepare_startup_warmup(&mut win_cfg, &sanitized_title, None);

    let window =
        PlatformWindow::new(&win_cfg).map_err(|err| format!("failed to open window: {err}"))?;

    let theme_editor_bridge = config.theme_editor_bridge.clone();
    let mut adapter = FacadeAppAdapter::new(config, app);
    let viewport_pass_factories = adapter.collect_viewport_pass_factories();
    let wake = adapter.wake_handle();
    let startup_handle = StartupHandle::new(wake.clone());
    let splash =
        SplashController::with_system_motion(adapter.config.splash.clone(), Instant::now());
    adapter.app.attach_wakeup(wake);
    adapter.app.attach_startup(startup_handle.clone());

    let mut runner = unbound_app::window_runner::WindowedRunner::new(adapter, &win_cfg)
        .with_app_icon(resolved_icon)
        .with_startup_warmup(warmup)
        .with_splash_controller(splash, startup_handle)
        .with_title_bar_config(runner_title_bar);

    if let Some(bridge) = theme_editor_bridge {
        runner = runner.with_theme_editor(
            bridge,
            crate::theme_editor::create_theme_editor_app_factory(),
        );
    }

    #[cfg(feature = "control-plane")]
    {
        runner = runner.with_control_plane_config(control_plane_cfg);
    }

    for factory in viewport_pass_factories {
        runner.register_viewport_pass_factory(move || factory());
    }

    window
        .run(runner)
        .map_err(|err| format!("event loop exited with error: {err}"))?;
    Ok(())
}

const FACADE_CONTENT_NODE_KEY: u64 = 0x554E_4246_4143_4144;

pub struct FacadeAppAdapter<A: UnboundApp> {
    config: AppConfig,
    app: A,
    wake: WakeHandle,
}

impl<A: UnboundApp> FacadeAppAdapter<A> {
    #[must_use]
    pub fn new(config: AppConfig, app: A) -> Self {
        Self {
            config,
            app,
            wake: WakeHandle::new(),
        }
    }

    #[must_use]
    pub fn wake_handle(&self) -> WakeHandle {
        self.wake.clone()
    }

    #[must_use]
    pub const fn app(&self) -> &A {
        &self.app
    }

    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }

    #[must_use]
    pub fn collect_viewport_pass_factories(&mut self) -> Vec<ViewportPassFactory> {
        collect_app_viewport_pass_factories(&mut self.app)
    }
}

impl<A: UnboundApp> Application for FacadeAppAdapter<A> {
    type State = ();

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        let (title_bar_height, caption_buttons_width) =
            if self.config.custom_title_bar && self.config.title_bar.enabled {
                (
                    self.config.title_bar.resolved_height(),
                    self.config.title_bar.resolved_caption_buttons_width(),
                )
            } else {
                (0.0, 0.0)
            };
        ctx.theme = resolve_theme_preference(
            self.config.theme_preference,
            None,
            self.config.initial_theme,
        );
        ctx.active_title_bar_height = title_bar_height;
        ctx.active_caption_buttons_width = caption_buttons_width;
        ctx.set_scale_osd_config(self.config.scale_osd);
        ctx.set_backdrop(backdrop_to_window_material(self.config.backdrop));
        ctx.set_backdrop_strength(self.config.effective_backdrop_strength());
        ctx.set_frame_pacing_config(self.config.frame_pacing);
        ctx.set_devtools_policy(self.config.devtools_policy);
        ctx.set_context_menu_screenshot_policy(self.config.context_menu_screenshot_policy);
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { pos, .. } => {
                ctx.pointer = pos;
                self.app.on_click(ctx, pos.x, pos.y);
            }
            AppEvent::PointerMove { pos, .. } => {
                ctx.pointer = pos;
                self.app.on_pointer_move(ctx, pos.x, pos.y);
            }
            AppEvent::Wheel { pos, delta, .. } => {
                ctx.pointer = pos;
                self.app.on_wheel(ctx, delta.x, delta.y);
            }
            _ => {}
        }
        if ctx.take_pending_dirty() {
            EventOutcome::new(DirtyFlags::PAINT)
        } else {
            EventOutcome::default()
        }
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        let (arena_buf, spans_buf) = view.take_text_arena_bufs();
        let scale = view.ctx.effective_scale;
        let (ctx, text_engine, glyph_cache, icon_atlas, atlas_clock) =
            view.context_and_shared_atlases_mut();
        let mut canvas =
            UiCanvas::with_shared_atlases(text_engine, glyph_cache, atlas_clock, icon_atlas, scale)
                .with_high_contrast(ctx.theme == ThemeKind::HighContrast)
                .with_surface_context(ctx.surface_context())
                .with_text_arena_bufs(arena_buf, spans_buf);
        self.app.draw(ctx, &mut canvas);
        let (arena_buf, spans_buf) = canvas.take_text_arena_bufs();
        let clip_aabbs = canvas.clip_aabbs();
        let (out, backdrops, custom_viewports, compare_diff_params) = canvas.into_widget_output();
        view.set_frame_text_arena(arena_buf, spans_buf, clip_aabbs);
        view.push_with_compare_diff(FACADE_CONTENT_NODE_KEY, out, compare_diff_params);
        for req in backdrops {
            view.request_backdrop(req);
        }
        for (idx, vp) in custom_viewports.into_iter().enumerate() {
            let mut node_desc = unbound_app::prelude::RawNodeDesc::container()
                .absolute()
                .size(vp.rect.size.x, vp.rect.size.y);
            node_desc.inset.left = vp.rect.origin.x;
            node_desc.inset.top = vp.rect.origin.y;
            let key = FACADE_CONTENT_NODE_KEY
                .wrapping_add(1)
                .wrapping_add((idx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
                ^ vp.viewport_id.raw();
            let desc = unbound_widgets::CustomViewportDesc {
                viewport_id: vp.viewport_id,
                size: vp.rect.size,
                radius: vp.radius,
                border_width: vp.border_width,
                border_color: vp.border_color,
                tint: vp.tint,
                opacity: vp.opacity,
                render_scale: vp.render_scale,
                placeholder_color: vp.placeholder_color,
                fallback_external_texture: vp.fallback_external_texture,
                texture_slot: vp.texture_slot,
                interactive: vp.interactive,
                suppress_middle_auto_scroll: vp.suppress_middle_auto_scroll,
                consume_wheel: vp.consume_wheel,
                cursor: vp.cursor,
                alt: vp.alt.as_str(),
                z: vp.z,
            };
            view.custom_viewport_with_layout(key, node_desc, desc);
        }
    }

    fn draw_scale_osd(
        &mut self,
        _state: &Self::State,
        frame: &ScaleOsdFrame,
        view: &mut ViewBuilder<'_>,
    ) -> bool {
        let scale = view.ctx.effective_scale;
        let (ctx, text_engine, glyph_cache, icon_atlas, atlas_clock) =
            view.context_and_shared_atlases_mut();
        let mut canvas =
            UiCanvas::with_shared_atlases(text_engine, glyph_cache, atlas_clock, icon_atlas, scale)
                .with_high_contrast(ctx.theme == ThemeKind::HighContrast)
                .with_surface_context(ctx.surface_context().with_supports_backdrop(false));
        let taken = self.app.draw_scale_osd(ctx, frame, &mut canvas);
        if taken {
            let out = canvas.into_topmost_overlay_output(MANAGED_SCALE_OSD_KEY, frame.pill_rect);
            view.push(MANAGED_SCALE_OSD_KEY, out);
            true
        } else {
            false
        }
    }

    fn on_after_layout(
        &mut self,
        _state: &mut Self::State,
        _layout: &LayoutQuery<'_>,
        ctx: &mut AppContext,
    ) -> DirtyFlags {
        self.app.poll_updates(ctx);
        if ctx.take_pending_dirty() {
            DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    fn on_app_exit(&mut self, _state: &mut Self::State, ctx: &mut AppContext) {
        self.app.on_app_exit(ctx);
    }

    fn capabilities(&self) -> Vec<CapabilitySpec> {
        collect_app_capabilities(&self.app).all_specs()
    }

    fn register_capabilities(&self, registrar: &mut CapabilityRegistrar) {
        registrar.extend(collect_app_capabilities(&self.app));
    }

    fn on_capability(
        &mut self,
        _state: &mut Self::State,
        method: &str,
        params: serde_json::Value,
        ctx: &InvocationContext,
        app_ctx: &mut AppContext,
    ) -> CapabilityResult {
        dispatch_app_capability(&mut self.app, method, params, ctx, app_ctx)
    }

    fn on_graceful_exit(
        &mut self,
        _state: &mut Self::State,
        ctx: &mut AppContext,
    ) -> GracefulExitDecision {
        self.app.on_graceful_exit(ctx)
    }

    fn on_health_check(&self, _state: &Self::State, ctx: &AppContext) -> Option<serde_json::Value> {
        self.app.on_health_check(ctx)
    }

    fn app_version_info(&self) -> Option<AppVersionInfo> {
        let app_name = derive_control_plane_app_name(
            self.config.control_plane_app_name.as_deref(),
            &self.config.title,
        );
        let version = self
            .app
            .app_version()
            .or(self.config.app_version.as_deref())
            .unwrap_or(env!("CARGO_PKG_VERSION"));
        Some(AppVersionInfo::new(app_name, version))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_bar_regions_use_flush_46x32_buttons_and_preserve_min_drag() {
        let regions = TitleBarRegions::compute(1000.0, DEFAULT_TITLE_BAR_HEIGHT);
        assert_eq!(regions.bar.size.y, 32.0);
        assert_eq!(regions.close_btn, Rect::new(954.0, 0.0, 46.0, 32.0));
        assert_eq!(regions.max_btn, Rect::new(908.0, 0.0, 46.0, 32.0));
        assert_eq!(regions.min_btn, Rect::new(862.0, 0.0, 46.0, 32.0));
        assert_eq!(regions.drag.size.x, 862.0);
        assert!(regions.icon.is_some());

        assert_eq!(
            hit_test_title_bar(regions, 980.0, 16.0),
            Some(TitleBarHit::Close)
        );
        assert_eq!(
            hit_test_title_bar(regions, 930.0, 16.0),
            Some(TitleBarHit::ToggleMaximize)
        );
        assert_eq!(
            hit_test_title_bar(regions, 880.0, 16.0),
            Some(TitleBarHit::Minimize)
        );
        assert_eq!(
            hit_test_title_bar(regions, 200.0, 16.0),
            Some(TitleBarHit::Drag)
        );
        assert_eq!(hit_test_title_bar(regions, 200.0, 80.0), None);

        let narrow = TitleBarRegions::compute(160.0, DEFAULT_TITLE_BAR_HEIGHT);
        assert!(narrow.drag.size.x >= TITLE_BAR_MIN_DRAG_WIDTH);
    }

    #[test]
    fn app_config_defaults_enable_mica_system_theme_and_direct_first_frame() {
        let cfg = AppConfig::default();
        assert!(cfg.custom_title_bar);
        assert!(cfg.show_title_bar_icon);
        assert_eq!(cfg.backdrop, BackdropPreference::Mica);
        assert_eq!(cfg.theme_preference, ThemePreference::System);
        assert!(!cfg.splash.enabled);
        assert!(SplashConfig::enabled().enabled);
        assert!(cfg.icon.is_none());
    }

    #[test]
    fn theme_preference_resolves_system_and_explicit_modes() {
        assert_eq!(
            resolve_theme_preference(ThemePreference::System, Some(true), ThemeKind::Light),
            ThemeKind::Dark
        );
        assert_eq!(
            resolve_theme_preference(ThemePreference::System, Some(false), ThemeKind::Dark),
            ThemeKind::Light
        );
        assert_eq!(
            resolve_theme_preference(ThemePreference::System, None, ThemeKind::Dark),
            ThemeKind::Dark
        );
        assert_eq!(
            resolve_theme_preference(ThemePreference::Light, Some(true), ThemeKind::Dark),
            ThemeKind::Light
        );
        assert_eq!(ThemePreference::System.resolve(true), ThemeKind::Dark);
        assert_eq!(ThemePreference::System.resolve(false), ThemeKind::Light);
    }

    #[test]
    fn backdrop_preference_maps_transparent_to_platform_material() {
        assert_eq!(
            backdrop_to_window_material(BackdropPreference::Transparent),
            Some(WindowBackdropMaterial::Transparent)
        );
        assert_eq!(backdrop_to_window_material(BackdropPreference::None), None);
    }

    #[test]
    fn title_bar_config_defaults_and_builders() {
        let default_cfg = TitleBarConfig::default();
        assert!(default_cfg.enabled);
        assert_eq!(default_cfg.height, TitleBarHeight::Compact);
        assert!(default_cfg.show_icon);
        assert!(default_cfg.subtitle.is_none());
        assert!(default_cfg.show_minimize);
        assert!(default_cfg.show_maximize);
        assert!(default_cfg.show_close);
        assert!(!default_cfg.show_bottom_divider);
        assert_eq!(default_cfg.backdrop_mode, TitleBarBackdropMode::Transparent);
        assert_eq!(default_cfg.resolved_height(), 32.0);
        assert!(default_cfg.resolve_transparent(true));
        assert!(default_cfg.resolve_transparent(false));

        let custom_cfg = TitleBarConfig::new()
            .height(TitleBarHeight::Tall)
            .subtitle("Workspace Preview")
            .show_icon(false)
            .show_minimize(false)
            .show_maximize(false)
            .show_close(true)
            .backdrop_mode(TitleBarBackdropMode::SolidSurface);
        assert_eq!(custom_cfg.height, TitleBarHeight::Tall);
        assert_eq!(custom_cfg.subtitle.as_deref(), Some("Workspace Preview"));
        assert!(!custom_cfg.show_icon);
        assert!(!custom_cfg.show_minimize);
        assert!(!custom_cfg.show_maximize);
        assert!(custom_cfg.show_close);
        assert_eq!(custom_cfg.resolved_height(), 48.0);
        assert!(!custom_cfg.resolve_transparent(true));

        let disabled_cfg = TitleBarConfig::new().enabled(false);
        assert_eq!(disabled_cfg.resolved_height(), 0.0);
    }

    #[test]
    fn title_bar_regions_respect_button_visibility_and_height() {
        let cfg = TitleBarConfig::new()
            .height(TitleBarHeight::Tall)
            .show_maximize(false);
        let regions = TitleBarRegions::compute_for_config(1000.0, &cfg, false);
        assert_eq!(regions.bar.size.y, 48.0);
        assert_eq!(regions.close_btn, Rect::new(954.0, 0.0, 46.0, 48.0));
        assert_eq!(regions.max_btn.size.x, 0.0);
        assert_eq!(regions.min_btn, Rect::new(908.0, 0.0, 46.0, 48.0));
        assert_eq!(regions.drag.size.x, 908.0);
        assert_eq!(
            hit_test_title_bar(regions, 930.0, 24.0),
            Some(TitleBarHit::Minimize)
        );
        assert_eq!(
            hit_test_title_bar(regions, 970.0, 24.0),
            Some(TitleBarHit::Close)
        );
        assert_eq!(
            hit_test_title_bar(regions, 500.0, 24.0),
            Some(TitleBarHit::Drag)
        );

        let close_only = TitleBarConfig::new()
            .height(TitleBarHeight::Custom(40.0))
            .show_minimize(false)
            .show_maximize(false)
            .show_close(true);
        let close_regions = TitleBarRegions::compute_for_config(800.0, &close_only, false);
        assert_eq!(close_regions.bar.size.y, 40.0);
        assert_eq!(close_regions.close_btn, Rect::new(754.0, 0.0, 46.0, 40.0));
        assert_eq!(close_regions.max_btn.size.x, 0.0);
        assert_eq!(close_regions.min_btn.size.x, 0.0);
        assert_eq!(close_regions.drag.size.x, 754.0);
    }

    #[test]
    fn app_config_defaults_enable_control_plane_and_support_builders() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.control_plane_policy, ControlPlanePolicy::Enabled);
        assert!(cfg.control_plane_app_name.is_none());

        let auto_cfg = AppConfig::default()
            .with_control_plane_policy(ControlPlanePolicy::Auto)
            .with_control_plane_app_name("Demo Studio");
        assert_eq!(auto_cfg.control_plane_policy, ControlPlanePolicy::Auto);
        assert_eq!(
            auto_cfg.control_plane_app_name.as_deref(),
            Some("Demo Studio")
        );

        let disabled_cfg = AppConfig::default().disable_control_plane();
        assert_eq!(
            disabled_cfg.control_plane_policy,
            ControlPlanePolicy::Disabled
        );
    }

    #[test]
    fn control_plane_app_name_derives_valid_slug() {
        assert_eq!(
            derive_control_plane_app_name(Some("My Custom App!"), "Ignored"),
            "my-custom-app"
        );
        assert_eq!(
            derive_control_plane_app_name(None, "Hello Unbound UI"),
            "hello-unbound-ui"
        );
        assert_eq!(
            derive_control_plane_app_name(Some("   "), "Tool_v2.0"),
            "tool_v2-0"
        );
    }

    #[derive(Default)]
    struct TestControlApp {
        counter: i64,
        last_action: Option<String>,
    }

    impl UnboundApp for TestControlApp {
        fn title(&self) -> &str {
            "Test Control App"
        }

        fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}

        fn control_commands(&self) -> Vec<ControlCommandSpec> {
            vec![ControlCommandSpec {
                name: String::from("app.increment"),
                description: String::from("Increment counter"),
                risk: CommandRisk::Mutating,
                params_schema: serde_json::json!({
                    "type": "object",
                    "properties": { "delta": { "type": "integer" } }
                }),
            }]
        }

        fn on_control_command(
            &mut self,
            method: &str,
            params: serde_json::Value,
        ) -> Result<serde_json::Value, String> {
            if method == "app.increment" {
                let delta = params
                    .get("delta")
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or(1);
                self.counter += delta;
                Ok(serde_json::json!({ "counter": self.counter }))
            } else {
                Err(format!("unknown control command: {method}"))
            }
        }

        fn inspect_controls(&self) -> Vec<CustomControlInfo> {
            vec![CustomControlInfo {
                control_id: String::from("main-canvas"),
                role: String::from("canvas"),
                label: String::from("Main Canvas"),
                state: serde_json::json!({ "counter": self.counter }),
                actions: vec![String::from("reset"), String::from("zoom")],
            }]
        }

        fn on_custom_control_action(
            &mut self,
            control_id: &str,
            action: &str,
            params: serde_json::Value,
        ) -> Result<serde_json::Value, String> {
            if control_id == "main-canvas" && action == "reset" {
                self.counter = 0;
                self.last_action = Some(format!("{control_id}.{action}:{params}"));
                Ok(serde_json::json!({ "ok": true, "counter": self.counter }))
            } else {
                Err(format!(
                    "unknown custom control action: {control_id}.{action}"
                ))
            }
        }
    }

    #[test]
    fn dual_track_control_command_collection_and_dispatch() {
        let mut app = TestControlApp {
            counter: 3,
            last_action: None,
        };

        let cmds = collect_app_control_commands(&app);
        assert!(cmds.iter().any(|c| c.name == CONTROL_INSPECT_COMMAND));
        assert!(cmds.iter().any(|c| c.name == CONTROL_ACTION_COMMAND));
        assert!(cmds.iter().any(|c| c.name == "app.increment"));

        let inc = dispatch_app_control_command(
            &mut app,
            "app.increment",
            serde_json::json!({ "delta": 4 }),
        )
        .expect("app.increment should succeed");
        assert_eq!(inc["counter"], 7);

        let inspected = dispatch_app_control_command(
            &mut app,
            CONTROL_INSPECT_COMMAND,
            serde_json::Value::Null,
        )
        .expect("app.control.inspect should succeed");
        let list = inspected.as_array().expect("controls should be an array");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["controlId"], "main-canvas");
        assert_eq!(list[0]["state"]["counter"], 7);

        let act = dispatch_app_control_command(
            &mut app,
            CONTROL_ACTION_COMMAND,
            serde_json::json!({
                "controlId": "main-canvas",
                "action": "reset",
                "params": { "reason": "test" }
            }),
        )
        .expect("app.control.action should succeed");
        assert_eq!(act["counter"], 0);
        assert!(app.last_action.is_some());

        assert!(
            dispatch_app_control_command(
                &mut app,
                CONTROL_ACTION_COMMAND,
                serde_json::json!({ "action": "reset" })
            )
            .is_err()
        );
        assert!(
            dispatch_app_control_command(&mut app, "app.missing", serde_json::Value::Null).is_err()
        );
    }

    #[test]
    fn run_app_headless_rejects_offscreen_for_ui_and_smoke_modes() {
        for mode in [
            unbound_app::LaunchMode::HeadlessUi,
            unbound_app::LaunchMode::HeadlessSmoke,
        ] {
            let opts = unbound_app::LaunchOptions {
                mode,
                offscreen: true,
                ..unbound_app::LaunchOptions::default()
            };
            let err = run_app_headless(AppConfig::default(), TestControlApp::default(), opts)
                .expect_err("run_app_headless must reject --offscreen");
            assert!(err.contains("--offscreen"), "unexpected error: {err}");
        }
    }

    #[test]
    fn facade_app_context_forwards_atomic_bounds_constraints_and_capabilities() {
        struct BoundsFacadeApp;
        impl UnboundApp for BoundsFacadeApp {
            fn title(&self) -> &str {
                "BoundsFacade"
            }
            fn poll_updates(&mut self, ctx: &mut AppContext) {
                assert!(ctx.supports_global_window_positioning());
                assert!(!ctx.is_maximized());
                ctx.set_window_outer_rect_current(unbound_platform::ScreenRect::new(
                    240, 120, 1280, 720,
                ));
                ctx.set_window_min_size(Some((640, 400)));
                ctx.set_window_max_size(Some((1920, 1080)));
                ctx.set_window_maximized_with_bounds(
                    false,
                    Some(unbound_platform::ScreenRect::new(100, 80, 1000, 700)),
                );
            }
            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }

        let adapter = FacadeAppAdapter::new(AppConfig::default(), BoundsFacadeApp);
        let mut rt = unbound_app::AppRuntime::new(adapter, Vec2::new(800.0, 600.0));
        rt.sync_supports_global_window_positioning(true);
        let _ = rt.frame(0.0);

        let cmds = rt.drain_window_commands();
        assert_eq!(
            cmds,
            vec![
                unbound_app::WindowCommand::SetOuterRect(unbound_platform::ScreenRect::new(
                    240, 120, 1280, 720,
                )),
                unbound_app::WindowCommand::SetMinSize(Some((640, 400))),
                unbound_app::WindowCommand::SetMaxSize(Some((1920, 1080))),
                unbound_app::WindowCommand::SetMaximized {
                    maximized: false,
                    normal_bounds: Some(unbound_platform::ScreenRect::new(100, 80, 1000, 700)),
                },
            ]
        );

        rt.sync_supports_global_window_positioning(false);
        rt.sync_window_maximized(true);
        let _ = rt.dispatch(unbound_app::AppEvent::PointerMove {
            pos: Vec2::new(10.0, 10.0),
            hovered: None,
        });
        assert!(!rt.context().supports_global_window_positioning());
        assert!(rt.context().is_maximized());
    }

    #[test]
    fn facade_app_context_forwards_content_shield_commands_and_clipboard_sequence() {
        let policy = unbound_platform::WindowContentShieldPolicy {
            cloak_on_minimize: true,
            cloak_on_session_lock: true,
            cloak_on_power_suspend: true,
            intercept_nc_minimize_button: true,
            enable_iconic_placeholder_on_trigger: true,
        };
        let spec = unbound_platform::IconicPlaceholderSpec::new(
            [0x1A, 0x1C, 0x20, 0xFF],
            [0xC0, 0xC4, 0xCC, 0xFF],
            unbound_platform::IconicPlaceholderEmblem::PadlockOutline,
        );
        let target = unbound_platform::WindowId(7);

        struct ShieldFacadeApp {
            policy: unbound_platform::WindowContentShieldPolicy,
            spec: unbound_platform::IconicPlaceholderSpec,
            target: unbound_platform::WindowId,
        }
        impl UnboundApp for ShieldFacadeApp {
            fn title(&self) -> &str {
                "ShieldFacade"
            }
            fn poll_updates(&mut self, ctx: &mut AppContext) {
                let _seq: u64 = ctx.clipboard_sequence_number();
                ctx.set_content_shield_policy(self.policy);
                ctx.set_content_shield_iconic_spec(self.spec);
                ctx.set_content_shield_active(true, Some(self.spec));
                ctx.minimize_window_after_present();
                ctx.hide_window_after_present();
                ctx.hide_window_after_immediate_cloak();
                ctx.set_target_content_shield_policy(self.target, self.policy);
                ctx.set_target_content_shield_active(self.target, true, None);
                ctx.hide_target_window_after_immediate_cloak(self.target);
            }
            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }

        let adapter = FacadeAppAdapter::new(
            AppConfig::default(),
            ShieldFacadeApp {
                policy,
                spec,
                target,
            },
        );
        let mut rt = unbound_app::AppRuntime::new(adapter, Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);

        let cmds = rt.drain_window_commands();
        assert_eq!(
            cmds,
            vec![
                unbound_app::WindowCommand::SetContentShieldPolicy(policy),
                unbound_app::WindowCommand::SetContentShieldIconicSpec(spec),
                unbound_app::WindowCommand::SetContentShieldActive {
                    active: true,
                    iconic_placeholder: Some(spec),
                },
                unbound_app::WindowCommand::MinimizeAfterCleanPresent,
                unbound_app::WindowCommand::HideAfterCleanPresent,
                unbound_app::WindowCommand::HideAfterImmediateCloak,
                unbound_app::WindowCommand::SetTargetContentShieldPolicy { target, policy },
                unbound_app::WindowCommand::SetTargetContentShieldActive {
                    target,
                    active: true,
                    iconic_placeholder: None,
                },
                unbound_app::WindowCommand::HideTargetAfterImmediateCloak { target },
            ]
        );
    }

    #[test]
    fn facade_app_context_exposes_dynamic_caption_width_and_ltr_rtl_safe_insets() {
        struct NoopApp;
        impl UnboundApp for NoopApp {
            fn title(&self) -> &str {
                "SafeInsetsFacade"
            }
            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }

        use unbound_app::Edges;

        let expected_3btn = WindowCaptionButtons::new().total_width();
        let adapter_default = FacadeAppAdapter::new(AppConfig::default(), NoopApp);
        let rt_default = unbound_app::AppRuntime::new(adapter_default, Vec2::new(800.0, 600.0));
        assert_eq!(rt_default.context().caption_buttons_width(), expected_3btn);
        assert_eq!(
            rt_default.context().title_bar_safe_insets(),
            Edges::ltrb(0.0, DEFAULT_TITLE_BAR_HEIGHT, expected_3btn, 0.0)
        );

        let expected_2btn = WindowCaptionButtons::new()
            .show_minimize(false)
            .total_width();
        let cfg_2btn = AppConfig {
            title_bar: TitleBarConfig::default()
                .height(TitleBarHeight::Tall)
                .show_minimize(false),
            ..AppConfig::default()
        };
        let adapter_2btn = FacadeAppAdapter::new(cfg_2btn, NoopApp);
        let mut rt = unbound_app::AppRuntime::new(adapter_2btn, Vec2::new(800.0, 600.0));
        rt.context_mut()
            .i18n
            .borrow_mut()
            .set_rtl_override(Some(true));
        let _ = rt.frame(0.0);
        assert_eq!(rt.context().caption_buttons_width(), expected_2btn);
        assert_eq!(
            rt.context().title_bar_safe_insets(),
            Edges::ltrb(expected_2btn, TitleBarHeight::Tall.px(), 0.0, 0.0)
        );

        let cfg_disabled = AppConfig {
            custom_title_bar: false,
            ..AppConfig::default()
        };
        let adapter_disabled = FacadeAppAdapter::new(cfg_disabled, NoopApp);
        let rt_disabled = unbound_app::AppRuntime::new(adapter_disabled, Vec2::new(800.0, 600.0));
        assert_eq!(rt_disabled.context().caption_buttons_width(), 0.0);
        assert_eq!(rt_disabled.context().title_bar_safe_insets(), Edges::ZERO);
    }

    #[test]
    fn app_config_backdrop_strength_defaults_and_sanitizes() {
        let default_cfg = AppConfig::default();
        assert_eq!(default_cfg.backdrop, BackdropPreference::Mica);
        assert!((default_cfg.backdrop_strength - DEFAULT_BACKDROP_STRENGTH).abs() < 1e-6);
        assert!((default_cfg.effective_backdrop_strength() - 1.0).abs() < 1e-6);

        let clamped_low = AppConfig::default()
            .with_backdrop(BackdropPreference::Acrylic)
            .with_backdrop_strength(-0.5);
        assert_eq!(clamped_low.backdrop, BackdropPreference::Acrylic);
        assert!((clamped_low.backdrop_strength - 0.0).abs() < 1e-6);

        let clamped_high = AppConfig::default().with_backdrop_strength(1.8);
        assert!((clamped_high.backdrop_strength - 1.0).abs() < 1e-6);

        let nan_cfg = AppConfig {
            backdrop_strength: f32::NAN,
            ..AppConfig::default()
        };
        assert!((nan_cfg.effective_backdrop_strength() - DEFAULT_BACKDROP_STRENGTH).abs() < 1e-6);

        let inf_cfg = AppConfig::default().with_backdrop_strength(f32::INFINITY);
        assert!((inf_cfg.backdrop_strength - DEFAULT_BACKDROP_STRENGTH).abs() < 1e-6);
    }

    #[test]
    fn resolve_facade_backdrop_clear_alpha_matches_dual_path_contract() {
        let (alpha_full, active_full) = resolve_facade_backdrop_clear_alpha_for_build(
            true,
            true,
            ThemeKind::Dark,
            1.0,
            true,
            Some(22621),
        );
        assert!((alpha_full - 0.0).abs() < 1e-6);
        assert!(active_full);

        let (alpha_half, active_half) = resolve_facade_backdrop_clear_alpha_for_build(
            true,
            true,
            ThemeKind::Dark,
            0.4,
            true,
            Some(22621),
        );
        assert!((alpha_half - 0.6).abs() < 1e-6);
        assert!(active_half);

        let (alpha_zero, active_zero) = resolve_facade_backdrop_clear_alpha_for_build(
            true,
            true,
            ThemeKind::Dark,
            0.0,
            true,
            Some(22621),
        );
        assert!((alpha_zero - 1.0).abs() < 1e-6);
        assert!(!active_zero);

        let (alpha_inactive, active_inactive) = resolve_facade_backdrop_clear_alpha_for_build(
            true,
            true,
            ThemeKind::Dark,
            0.8,
            false,
            Some(22621),
        );
        assert!((alpha_inactive - 0.2).abs() < 1e-6);
        assert!(active_inactive);

        let (alpha_nan, active_nan) = resolve_facade_backdrop_clear_alpha_for_build(
            true,
            true,
            ThemeKind::Light,
            f32::NAN,
            true,
            Some(22621),
        );
        assert!((alpha_nan - 0.0).abs() < 1e-6);
        assert!(active_nan);

        assert_eq!(
            resolve_facade_backdrop_clear_alpha_for_build(
                true,
                false,
                ThemeKind::Dark,
                0.8,
                true,
                Some(22621)
            ),
            (1.0, false)
        );
        assert_eq!(
            resolve_facade_backdrop_clear_alpha_for_build(
                true,
                true,
                ThemeKind::HighContrast,
                0.8,
                true,
                Some(22621)
            ),
            (1.0, false)
        );
        assert_eq!(
            resolve_facade_backdrop_clear_alpha_for_build(
                false,
                true,
                ThemeKind::Dark,
                0.8,
                true,
                Some(22621)
            ),
            (1.0, false)
        );
        assert_eq!(
            resolve_facade_backdrop_clear_alpha_for_build(
                true,
                true,
                ThemeKind::Dark,
                0.8,
                true,
                None
            ),
            (1.0, false)
        );
        if unbound_platform::windows_build().is_none() {
            assert_eq!(
                resolve_facade_backdrop_clear_alpha(true, true, ThemeKind::Dark, 0.8, true),
                (1.0, false)
            );
        }
    }

    #[test]
    fn facade_app_adapter_syncs_startup_and_runtime_backdrop_and_strength() {
        struct BackdropFacadeApp {
            stage: u8,
        }
        impl UnboundApp for BackdropFacadeApp {
            fn title(&self) -> &str {
                "BackdropFacade"
            }
            fn on_pointer_move(&mut self, ctx: &mut AppContext, _x: f32, _y: f32) {
                if self.stage == 0 {
                    self.stage = 1;
                    assert_eq!(ctx.backdrop(), Some(WindowBackdropMaterial::Tabbed));
                    assert!((ctx.backdrop_strength() - 0.35).abs() < 1e-6);
                    ctx.set_backdrop(Some(WindowBackdropMaterial::Acrylic));
                    ctx.set_backdrop_strength(0.65);
                } else if self.stage == 1 {
                    self.stage = 2;
                    assert_eq!(ctx.backdrop(), Some(WindowBackdropMaterial::Acrylic));
                    assert!((ctx.backdrop_strength() - 0.65).abs() < 1e-6);
                    ctx.set_backdrop_strength(f32::NAN);
                    ctx.set_backdrop(None);
                }
            }
            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }

        let cfg = AppConfig::default()
            .with_backdrop(BackdropPreference::Tabbed)
            .with_backdrop_strength(0.35);
        let adapter = FacadeAppAdapter::new(cfg, BackdropFacadeApp { stage: 0 });
        let mut rt = unbound_app::AppRuntime::new(adapter, Vec2::new(800.0, 600.0));

        assert_eq!(rt.backdrop(), Some(WindowBackdropMaterial::Tabbed));
        assert!((rt.backdrop_strength() - 0.35).abs() < 1e-6);

        let _ = rt.dispatch(unbound_app::AppEvent::PointerMove {
            pos: Vec2::new(10.0, 10.0),
            hovered: None,
        });
        assert_eq!(rt.backdrop(), Some(WindowBackdropMaterial::Acrylic));
        assert!((rt.backdrop_strength() - 0.65).abs() < 1e-6);
        assert_eq!(
            rt.context().backdrop(),
            Some(WindowBackdropMaterial::Acrylic)
        );
        assert!((rt.context().backdrop_strength() - 0.65).abs() < 1e-6);

        let _ = rt.dispatch(unbound_app::AppEvent::PointerMove {
            pos: Vec2::new(20.0, 20.0),
            hovered: None,
        });
        assert_eq!(rt.backdrop(), None);
        assert!((rt.backdrop_strength() - DEFAULT_BACKDROP_STRENGTH).abs() < 1e-6);
        assert_eq!(rt.context().backdrop(), None);
        assert!((rt.context().backdrop_strength() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn upgrade_present_for_backdrop_upgrades_once_from_none_without_thrashing() {
        let mut present = PresentConfig::from_sync_mode(&[], unbound_gpu::PresentSyncMode::Auto);
        assert_eq!(present.composite_alpha, CompositeAlphaMode::Opaque);

        assert!(!upgrade_present_for_backdrop(&mut present, true, false));
        assert_eq!(present.composite_alpha, CompositeAlphaMode::Opaque);

        assert!(upgrade_present_for_backdrop(&mut present, true, true));
        assert_eq!(present.composite_alpha, CompositeAlphaMode::PreMultiplied);

        assert!(!upgrade_present_for_backdrop(&mut present, true, true));
        assert!(!upgrade_present_for_backdrop(&mut present, true, false));
        assert_eq!(present.composite_alpha, CompositeAlphaMode::PreMultiplied);

        let mut sw_present = PresentConfig::from_sync_mode(&[], unbound_gpu::PresentSyncMode::Auto);
        assert!(!upgrade_present_for_backdrop(&mut sw_present, false, true));
        assert_eq!(sw_present.composite_alpha, CompositeAlphaMode::Opaque);
    }

    #[test]
    fn facade_app_adapter_forwards_devtools_and_screenshot_policies_to_runtime() {
        struct PolicyTestApp;
        impl UnboundApp for PolicyTestApp {
            fn title(&self) -> &str {
                "PolicyTest"
            }

            fn draw(&mut self, _ctx: &AppContext, canvas: &mut UiCanvas<'_>) {
                canvas.text_elided(
                    Rect::new(16.0, 48.0, 120.0, 24.0),
                    "Complete unelided text from UiCanvas arena",
                    14.0,
                    unbound_theme::Token::TEXT_PRIMARY,
                );
            }
        }

        let cfg = AppConfig::default()
            .with_devtools_policy(DevToolsPolicy::HotkeyOnly)
            .with_context_menu_screenshot_policy(unbound_app::ContextMenuScreenshotPolicy::Always);
        let adapter = FacadeAppAdapter::new(cfg, PolicyTestApp);
        let mut rt = unbound_app::AppRuntime::new(adapter, Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.016);

        assert_eq!(rt.devtools_policy(), DevToolsPolicy::HotkeyOnly);
        assert_eq!(
            rt.context_menu_screenshot_policy(),
            unbound_app::ContextMenuScreenshotPolicy::Always
        );
        assert_eq!(
            rt.last_frame_text_arena().hit_test(Vec2::new(30.0, 56.0)),
            Some("Complete unelided text from UiCanvas arena")
        );
    }

    #[test]
    fn facade_app_adapter_shares_runtime_text_and_icon_atlases() {
        struct SharedAtlasTestApp;
        impl UnboundApp for SharedAtlasTestApp {
            fn title(&self) -> &str {
                "SharedAtlasTest"
            }

            fn draw(&mut self, _ctx: &AppContext, canvas: &mut UiCanvas<'_>) {
                canvas.text(
                    Vec2::new(16.0, 48.0),
                    "Hello Shared Atlas",
                    14.0,
                    unbound_theme::Token::TEXT_PRIMARY,
                );
                canvas.icon(
                    Rect::new(16.0, 80.0, 20.0, 20.0),
                    &unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::Settings),
                    unbound_theme::Token::TEXT_PRIMARY,
                );
            }
        }

        let adapter = FacadeAppAdapter::new(AppConfig::default(), SharedAtlasTestApp);
        let mut rt = unbound_app::AppRuntime::new(adapter, Vec2::new(640.0, 480.0));
        let report = rt.frame(0.016);

        assert!(
            !report.atlas_uploads.is_empty(),
            "report.atlas_uploads must be non-empty when FacadeAppAdapter draws text and monochrome icons"
        );
        assert!(
            report
                .atlas_uploads
                .iter()
                .any(|u| u.kind == unbound_gpu::atlas::AtlasKind::R8),
            "report.atlas_uploads must contain R8 uploads for glyphs and monochrome icons"
        );
        let stats = rt.icon_atlas_stats();
        assert!(
            stats.r8_entries > 0,
            "monochrome icon should be written directly to shared AppRuntime IconAtlas, got r8_entries={}",
            stats.r8_entries
        );
        assert!(
            report.atlas_uploads.len() >= 2,
            "drawing both text and a monochrome icon should produce multiple atlas uploads, got {}",
            report.atlas_uploads.len()
        );
    }

    #[test]
    fn sanitize_helpers_guard_title_dimensions_scale_and_env_flags() {
        assert_eq!(sanitize_window_title("Hello\0\r\nWorld"), "HelloWorld");
        let long_utf8 = "\u{6D4B}\u{8BD5}\u{6807}\u{9898}".repeat(100);
        let truncated = sanitize_window_title(&long_utf8);
        assert!(truncated.len() <= MAX_WINDOW_TITLE_BYTES);
        assert!(truncated.is_char_boundary(truncated.len()));

        assert_eq!(sanitize_window_dimensions(0, 0, 800, 600), (1, 1, 1, 1));
        assert_eq!(
            sanitize_window_dimensions(640, 480, 900, 300),
            (640, 480, 640, 300)
        );

        assert_eq!(sanitize_scale_factor(f32::NAN), None);
        assert_eq!(sanitize_scale_factor(f32::INFINITY), None);
        assert_eq!(sanitize_scale_factor(0.0), None);
        assert_eq!(sanitize_scale_factor(-2.0), None);
        assert_eq!(sanitize_scale_factor(0.1), Some(0.25));
        assert_eq!(sanitize_scale_factor(32.0), Some(16.0));
        assert_eq!(sanitize_scale_factor(1.5), Some(1.5));

        assert!(parse_env_bool_flag("1"));
        assert!(parse_env_bool_flag("  true "));
        assert!(parse_env_bool_flag("TRUE"));
        assert!(!parse_env_bool_flag("0"));
        assert!(!parse_env_bool_flag(""));
    }

    #[test]
    fn title_bar_regions_and_adapter_handle_non_finite_and_disabled_title_bar() {
        let regions = TitleBarRegions::compute(f32::INFINITY, f32::NAN);
        assert_eq!(regions.bar.size.x, 0.0);
        assert_eq!(regions.bar.size.y, 24.0);
        assert!(regions.drag.size.x.is_finite());

        struct DummyApp;
        impl UnboundApp for DummyApp {
            fn title(&self) -> &str {
                "Dummy"
            }
            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }
        let cfg = AppConfig {
            title_bar: TitleBarConfig::new().enabled(false),
            ..Default::default()
        };
        let mut adapter = FacadeAppAdapter::new(cfg, DummyApp);
        let mut ctx = AppContext::new(Vec2::new(800.0, 600.0));
        adapter.init(&mut ctx);
        assert_eq!(ctx.active_title_bar_height, 0.0);
        assert_eq!(ctx.active_caption_buttons_width, 0.0);
    }
}
