use std::sync::{Arc, Mutex};
use std::time::Instant;

use unbound_gpu::atlas::AtlasSet;
use unbound_gpu::data::PassLayer;
use unbound_gpu::device::Gpu;
use unbound_gpu::frame::{Camera, Renderer, SceneUpload};
use unbound_gpu::surface::{AcquireOutcome, Surface, Swapchain};
use unbound_gpu::swapchain::{CompositeAlphaMode, PresentConfig};
use unbound_i18n::Locale;
use unbound_math::Vec2;
use unbound_platform::{
    ButtonState, ImeEvent, Modifiers as PlatformModifiers, NativeWindow, PlatformEvent,
    SystemClipboard, WindowConfig, WindowId, WindowRole,
};
use unbound_theme::{
    AccessibilityContext, CornerContext, CustomPaletteSet, Palette, ResolvedTheme, SurfaceStyle,
    ThemeDiagnostics, ThemeDirtyFlags, ThemeFile, ThemeKind, ThemeLut, ThemeMeta,
    ThemeResolveContext, ThemeSet, Token, apply_l2_accessibility_degradation,
};
use unbound_widgets::StylePatch;

use crate::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    WindowCommand,
};

pub const THEME_EDITOR_WINDOW_DEFAULT_WIDTH: u32 = 460;
pub const THEME_EDITOR_WINDOW_DEFAULT_HEIGHT: u32 = 760;
pub const THEME_EDITOR_WINDOW_MIN_WIDTH: u32 = 420;
pub const THEME_EDITOR_WINDOW_MIN_HEIGHT: u32 = 560;

#[must_use]
pub const fn theme_editor_window_host_capabilities() -> crate::host_capabilities::HostCapabilities {
    crate::host_capabilities::HostCapabilities::desktop_app()
}

#[must_use]
pub fn format_theme_editor_window_title_for_locale(target_title: &str, locale: Locale) -> String {
    let base = if locale.is_zh() {
        "主题编辑器"
    } else {
        "Theme Editor"
    };
    let trimmed = target_title.trim();
    if trimmed.is_empty() {
        base.to_owned()
    } else {
        format!("{base} - {trimmed}")
    }
}

#[must_use]
pub fn format_theme_editor_window_title(target_title: &str) -> String {
    format_theme_editor_window_title_for_locale(target_title, Locale::ZhCn)
}

#[must_use]
pub fn theme_editor_window_config_for_locale(
    target_title: &str,
    owner: Option<WindowId>,
    locale: Locale,
) -> WindowConfig {
    let title = format_theme_editor_window_title_for_locale(target_title, locale);
    let config = WindowConfig {
        title,
        width: THEME_EDITOR_WINDOW_DEFAULT_WIDTH,
        height: THEME_EDITOR_WINDOW_DEFAULT_HEIGHT,
        resizable: true,
        decorations: false,
        min_width: THEME_EDITOR_WINDOW_MIN_WIDTH,
        min_height: THEME_EDITOR_WINDOW_MIN_HEIGHT,
        visible: true,
        role: WindowRole::Standard,
        owner,
        ..WindowConfig::default()
    };
    theme_editor_window_host_capabilities().apply_to_window_config(config)
}

#[must_use]
pub fn theme_editor_window_config(target_title: &str, owner: Option<WindowId>) -> WindowConfig {
    theme_editor_window_config_for_locale(target_title, owner, Locale::ZhCn)
}

#[must_use]
pub const fn resolve_safe_editor_theme_kind(host_theme: ThemeKind) -> ThemeKind {
    host_theme
}

#[must_use]
pub fn safe_theme_palette(host_theme: ThemeKind) -> Palette {
    let safe_kind = resolve_safe_editor_theme_kind(host_theme);
    ThemeSet::default_set().palette(safe_kind).clone()
}

#[must_use]
pub fn safe_theme_lut(host_theme: ThemeKind) -> ThemeLut {
    ThemeLut::from_palette(&safe_theme_palette(host_theme))
}

pub fn enforce_safe_editor_theme_on_context(ctx: &mut AppContext, host_theme: ThemeKind) {
    let safe_kind = resolve_safe_editor_theme_kind(host_theme);
    let _ = ctx.clear_custom_palettes();
    let _ = ctx.clear_resolved_theme();
    let _ = ctx.clear_widget_style_defaults();
    ctx.set_theme(safe_kind);
    let a11y = AccessibilityContext::new(safe_kind, ctx.transparency_enabled());
    if a11y.forces_solid() {
        ctx.set_surface_style(SurfaceStyle::Solid);
    }
}

#[must_use]
pub fn theme_dirty_flags_to_app_dirty_flags(flags: ThemeDirtyFlags) -> DirtyFlags {
    if flags.is_empty() {
        return DirtyFlags::NONE;
    }
    let mut out = DirtyFlags::PAINT;
    if flags.contains(ThemeDirtyFlags::VISUAL_UNIFORM)
        || flags.contains(ThemeDirtyFlags::PIPELINE_MATERIAL)
    {
        out |= DirtyFlags::THEME_LUT;
    }
    if flags.contains(ThemeDirtyFlags::GEOMETRY_PAINT)
        || flags.contains(ThemeDirtyFlags::PIPELINE_MATERIAL)
    {
        out |= DirtyFlags::CHROME_PAINT;
    }
    if flags.contains(ThemeDirtyFlags::LAYOUT_METRICS) {
        out |= DirtyFlags::LAYOUT;
    }
    out
}

pub fn apply_resolved_theme_to_context(
    ctx: &mut AppContext,
    resolved: &ResolvedTheme,
    flags: ThemeDirtyFlags,
) -> DirtyFlags {
    let a11y = AccessibilityContext::new(resolved.theme_kind, ctx.transparency_enabled());
    let mut normalized = resolved.clone();
    if a11y.forces_solid() {
        let mut diagnostics = ThemeDiagnostics::new();
        normalized.surface =
            apply_l2_accessibility_degradation(normalized.surface, a11y, &mut diagnostics);
    }

    let was_resolved_absent = ctx.resolved_theme().is_none();
    let mut palettes = ctx.custom_palettes().cloned().unwrap_or_else(|| {
        let defaults = ThemeSet::default_set();
        CustomPaletteSet::new(
            defaults.palette(ThemeKind::Light).clone(),
            defaults.palette(ThemeKind::Dark).clone(),
        )
    });
    let palette_changed = match normalized.theme_kind {
        ThemeKind::Light => {
            let changed = palettes.light != normalized.palette;
            palettes.light = normalized.palette.clone();
            changed
        }
        ThemeKind::Dark => {
            let changed = palettes.dark != normalized.palette;
            palettes.dark = normalized.palette.clone();
            changed
        }
        ThemeKind::HighContrast => {
            let changed = palettes.high_contrast.as_ref() != Some(&normalized.palette);
            palettes.high_contrast = Some(normalized.palette.clone());
            changed
        }
    };
    let should_sync_palettes = ctx.custom_palettes().is_none() || palette_changed;
    if should_sync_palettes {
        ctx.set_custom_palettes(palettes);
    }

    let surface_changed = ctx.surface_style() != normalized.surface.effective_style;
    if surface_changed {
        ctx.set_surface_style(normalized.surface.effective_style);
    }

    let existing_defaults = ctx
        .widget_style_defaults()
        .map(|defaults| **defaults)
        .unwrap_or_default();
    let floating_panel_patch = StylePatch::new()
        .with_bg(Token::FLOATING_GLASS_PANEL_TINT)
        .with_border(Token::FLOATING_GLASS_BORDER)
        .with_border_width(normalized.surface.border_width)
        .with_radius(normalized.metrics.panel_outer_radius)
        .merge(existing_defaults.floating_panel);
    let canvas_toolbar_patch = StylePatch::new()
        .with_bg(Token::FLOATING_GLASS_TINT)
        .with_border(Token::FLOATING_GLASS_BORDER)
        .with_border_width(normalized.surface.border_width)
        .with_radius(normalized.metrics.bar_outer_radius)
        .with_height(normalized.metrics.bar_h)
        .merge(existing_defaults.canvas_toolbar);
    let bridged_defaults = existing_defaults
        .with_tab_active_style(normalized.surface.tab_active_style)
        .with_floating_panel(floating_panel_patch)
        .with_canvas_toolbar(canvas_toolbar_patch);

    let mut out = theme_dirty_flags_to_app_dirty_flags(flags);
    if should_sync_palettes || was_resolved_absent {
        out |= DirtyFlags::THEME_LUT | DirtyFlags::PAINT;
    }
    if surface_changed {
        out |= DirtyFlags::CHROME_PAINT | DirtyFlags::PAINT;
    }

    ctx.set_resolved_theme_with_dirty(Arc::new(normalized), DirtyFlags::NONE);
    ctx.set_widget_style_defaults_with_dirty(Arc::new(bridged_defaults), DirtyFlags::NONE);
    if out != DirtyFlags::NONE {
        ctx.mark_pending_dirty(out);
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeEditorHostEnv {
    pub host_theme: ThemeKind,
    pub a11y: AccessibilityContext,
    pub corner_ctx: CornerContext,
    pub dpi_scale: f32,
    pub host_title: String,
    pub locale: Locale,
}

impl Default for ThemeEditorHostEnv {
    fn default() -> Self {
        Self {
            host_theme: ThemeKind::Dark,
            a11y: AccessibilityContext::new(ThemeKind::Dark, true),
            corner_ctx: CornerContext::default(),
            dpi_scale: 1.0,
            host_title: String::new(),
            locale: Locale::default(),
        }
    }
}

impl ThemeEditorHostEnv {
    #[must_use]
    pub const fn resolve_context(&self) -> ThemeResolveContext {
        ThemeResolveContext::new(self.a11y, self.corner_ctx, self.dpi_scale)
    }
}

#[derive(Clone, Debug)]
pub struct ThemeEditorHostUpdate {
    pub resolved: ResolvedTheme,
    pub dirty_flags: ThemeDirtyFlags,
    pub committed_file: Option<ThemeFile>,
}

#[derive(Debug)]
struct ThemeEditorBridgeInner {
    initial_file: ThemeFile,
    host_env: ThemeEditorHostEnv,
    keep_host_active_preview: bool,
    editor_open: bool,
    pending_host_update: Option<ThemeEditorHostUpdate>,
    pending_open_request: bool,
    pending_close_request: bool,
    host_env_generation: u64,
}

#[derive(Clone, Debug)]
pub struct ThemeEditorBridge {
    inner: Arc<Mutex<ThemeEditorBridgeInner>>,
}

impl ThemeEditorBridge {
    #[must_use]
    pub fn new(initial_file: ThemeFile, host_env: ThemeEditorHostEnv) -> Self {
        Self {
            inner: Arc::new(Mutex::new(ThemeEditorBridgeInner {
                initial_file,
                host_env,
                keep_host_active_preview: true,
                editor_open: false,
                pending_host_update: None,
                pending_open_request: false,
                pending_close_request: false,
                host_env_generation: 1,
            })),
        }
    }

    #[must_use]
    pub fn initial_file(&self) -> ThemeFile {
        self.inner
            .lock()
            .map(|guard| guard.initial_file.clone())
            .unwrap_or_else(|_| ThemeFile::new(ThemeMeta::default()))
    }

    #[must_use]
    pub fn host_env(&self) -> ThemeEditorHostEnv {
        self.inner
            .lock()
            .map(|guard| guard.host_env.clone())
            .unwrap_or_default()
    }

    #[must_use]
    pub fn host_env_generation(&self) -> u64 {
        self.inner
            .lock()
            .map(|guard| guard.host_env_generation)
            .unwrap_or(0)
    }

    pub fn sync_host_environment(&self, env: ThemeEditorHostEnv) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return false;
        };
        if guard.host_env == env {
            return false;
        }
        guard.host_env = env;
        guard.host_env_generation = guard.host_env_generation.wrapping_add(1).max(1);
        true
    }

    pub fn request_open(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.pending_open_request = true;
            guard.pending_close_request = false;
        }
    }

    pub fn request_close(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.pending_close_request = true;
            guard.pending_open_request = false;
        }
    }

    #[must_use]
    pub fn take_open_request(&self) -> bool {
        self.inner
            .lock()
            .map(|mut guard| std::mem::take(&mut guard.pending_open_request))
            .unwrap_or(false)
    }

    #[must_use]
    pub fn take_close_request(&self) -> bool {
        self.inner
            .lock()
            .map(|mut guard| std::mem::take(&mut guard.pending_close_request))
            .unwrap_or(false)
    }

    pub fn set_editor_open(&self, open: bool) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.editor_open = open;
        }
    }

    #[must_use]
    pub fn is_editor_open(&self) -> bool {
        self.inner
            .lock()
            .map(|guard| guard.editor_open)
            .unwrap_or(false)
    }

    pub fn set_keep_host_active_preview(&self, enabled: bool) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.keep_host_active_preview = enabled;
        }
    }

    #[must_use]
    pub fn keep_host_active_preview(&self) -> bool {
        self.inner
            .lock()
            .map(|guard| guard.keep_host_active_preview)
            .unwrap_or(false)
    }

    pub fn publish_host_update(&self, update: ThemeEditorHostUpdate) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(ref committed) = update.committed_file {
                guard.initial_file = committed.clone();
            }
            guard.pending_host_update = Some(update);
        }
    }

    #[must_use]
    pub fn take_host_update(&self) -> Option<ThemeEditorHostUpdate> {
        self.inner
            .lock()
            .ok()
            .and_then(|mut guard| guard.pending_host_update.take())
    }
}

pub trait ErasedThemeEditorApp: 'static {
    fn init_erased(&mut self, ctx: &mut AppContext);
    fn reduce_erased(&mut self, event: AppEvent, ctx: &mut AppContext) -> EventOutcome;
    fn view_erased(&mut self, view: &mut ViewBuilder<'_>);
}

struct TypedThemeEditorApp<A: Application> {
    app: A,
    state: Option<A::State>,
}

impl<A: Application + 'static> ErasedThemeEditorApp for TypedThemeEditorApp<A> {
    fn init_erased(&mut self, ctx: &mut AppContext) {
        self.state = Some(self.app.init(ctx));
    }

    fn reduce_erased(&mut self, event: AppEvent, ctx: &mut AppContext) -> EventOutcome {
        let state = self.state.get_or_insert_with(|| self.app.init(ctx));
        self.app.reduce(state, event, ctx)
    }

    fn view_erased(&mut self, view: &mut ViewBuilder<'_>) {
        if let Some(state) = self.state.as_ref() {
            self.app.view(state, view);
        }
    }
}

pub struct ThemeEditorBoxedApp {
    inner: Box<dyn ErasedThemeEditorApp>,
}

impl ThemeEditorBoxedApp {
    #[must_use]
    pub fn new<A: Application + 'static>(app: A) -> Self {
        Self {
            inner: Box::new(TypedThemeEditorApp { app, state: None }),
        }
    }
}

impl Application for ThemeEditorBoxedApp {
    type State = ();

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        self.inner.init_erased(ctx);
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        self.inner.reduce_erased(event, ctx)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        self.inner.view_erased(view);
    }
}

pub type ThemeEditorAppFactory = Box<dyn FnMut(ThemeEditorBridge) -> ThemeEditorBoxedApp + 'static>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThemeEditorEventOutcome {
    pub close_requested: bool,
    pub minimized_changed: bool,
    pub needs_redraw: bool,
}

pub struct ThemeEditorWindowSurface {
    window_id: WindowId,
    owner_window_id: Option<WindowId>,
    surface: Surface,
    swapchain: Swapchain,
    renderer: Renderer,
    atlases: Arc<AtlasSet>,
    runtime: AppRuntime<ThemeEditorBoxedApp>,
    bridge: ThemeEditorBridge,
    viewport: Vec2,
    physical_size: (u32, u32),
    scale: f32,
    pointer: Vec2,
    modifiers: PlatformModifiers,
    last_clock_sync: Instant,
    title: String,
    host_theme: ThemeKind,
    locale: Locale,
    minimized: bool,
    scene_generation: u64,
    swapchain_dirty: bool,
    ime_allowed: Option<bool>,
    pub dirty: bool,
}

impl ThemeEditorWindowSurface {
    pub fn create(
        gpu: Arc<Gpu>,
        window: &NativeWindow,
        target_title: &str,
        owner_window_id: Option<WindowId>,
        host_theme: ThemeKind,
        bridge: ThemeEditorBridge,
        app: ThemeEditorBoxedApp,
    ) -> Result<Self, String> {
        let size = window.inner_size();
        let (width, height) = (size.width.max(1), size.height.max(1));
        let scale = (window.scale_factor() as f32).clamp(0.5, 4.0);
        let window_id = WindowId(window.id().0 as u64);

        let surface = window
            .create_vulkan_surface(&gpu)
            .map_err(|err| format!("theme editor window surface creation failed: {err:?}"))?;
        let present = PresentConfig::from_sync_mode(
            &gpu.enabled_device_extensions,
            unbound_gpu::PresentSyncMode::Auto,
        )
        .with_composite_alpha(CompositeAlphaMode::Opaque);
        let swapchain = match Swapchain::new(&gpu, &surface, width, height, &present) {
            Ok(sc) => sc,
            Err(err) => {
                surface.destroy(&gpu);
                return Err(format!(
                    "theme editor window swapchain creation failed: {err:?}"
                ));
            }
        };
        let mut renderer = match Renderer::new_shared(Arc::clone(&gpu), width, height) {
            Ok(r) => r,
            Err(err) => {
                swapchain.destroy(&gpu);
                surface.destroy(&gpu);
                return Err(format!(
                    "theme editor window renderer creation failed: {err:?}"
                ));
            }
        };
        let atlases = match AtlasSet::new(&renderer.gpu, 64) {
            Ok(a) => Arc::new(a),
            Err(err) => {
                swapchain.destroy(&renderer.gpu);
                surface.destroy(&renderer.gpu);
                renderer.destroy();
                return Err(format!(
                    "theme editor window atlas creation failed: {err:?}"
                ));
            }
        };
        if let Err(err) = renderer.install_atlases(Arc::clone(&atlases)) {
            atlases.free();
            swapchain.destroy(&renderer.gpu);
            surface.destroy(&renderer.gpu);
            renderer.destroy();
            return Err(format!("theme editor window atlas install failed: {err:?}"));
        }

        let initial_locale = bridge.host_env().locale;
        let title = format_theme_editor_window_title_for_locale(target_title, initial_locale);
        window.set_title(&title);

        let viewport = Vec2::new(
            (width as f32 / scale).max(1.0),
            (height as f32 / scale).max(1.0),
        );
        let mut runtime = AppRuntime::new(app, viewport);
        runtime.set_clipboard(Box::new(SystemClipboard::new()));
        runtime.context_mut().set_locale_enum(initial_locale);
        let safe_theme = resolve_safe_editor_theme_kind(host_theme);
        enforce_safe_editor_theme_on_context(runtime.context_mut(), safe_theme);
        let _ = runtime.sync_physical_viewport(Vec2::new(width as f32, height as f32), scale);
        runtime.mark(DirtyFlags::ALL);
        bridge.set_editor_open(true);

        Ok(Self {
            window_id,
            owner_window_id,
            surface,
            swapchain,
            renderer,
            atlases,
            runtime,
            bridge,
            viewport,
            physical_size: (width, height),
            scale,
            pointer: Vec2::ZERO,
            modifiers: PlatformModifiers::default(),
            last_clock_sync: Instant::now(),
            title,
            host_theme: safe_theme,
            locale: initial_locale,
            minimized: false,
            scene_generation: 0,
            swapchain_dirty: false,
            ime_allowed: None,
            dirty: true,
        })
    }

    #[must_use]
    pub const fn window_id(&self) -> WindowId {
        self.window_id
    }

    #[must_use]
    pub const fn owner_window_id(&self) -> Option<WindowId> {
        self.owner_window_id
    }

    #[must_use]
    pub const fn viewport(&self) -> Vec2 {
        self.viewport
    }

    #[must_use]
    pub const fn scale(&self) -> f32 {
        self.scale
    }

    #[must_use]
    pub const fn is_minimized(&self) -> bool {
        self.minimized
    }

    #[must_use]
    pub fn should_force_host_active_appearance(&self) -> bool {
        !self.minimized && self.bridge.keep_host_active_preview()
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
        self.runtime.mark(DirtyFlags::PAINT);
    }

    pub fn sync_safe_theme_from_host(&mut self, host_theme: ThemeKind) {
        let safe_kind = resolve_safe_editor_theme_kind(host_theme);
        let prev_theme = self.runtime.context().theme;
        enforce_safe_editor_theme_on_context(self.runtime.context_mut(), safe_kind);
        if self.host_theme != safe_kind || prev_theme != safe_kind {
            self.host_theme = safe_kind;
            let _ = self.runtime.set_theme(safe_kind);
            self.dirty = true;
        }
    }

    pub fn set_title(&mut self, window: &NativeWindow, target_title: &str) {
        let next = format_theme_editor_window_title_for_locale(target_title, self.locale);
        if self.title != next {
            self.title = next;
            window.set_title(&self.title);
        }
    }

    pub fn resize(&mut self, physical_width: u32, physical_height: u32, scale: f32) {
        let w = physical_width.max(1);
        let h = physical_height.max(1);
        let safe_scale = if scale.is_finite() && scale > 0.0 {
            scale.clamp(0.5, 4.0)
        } else {
            self.scale
        };
        if self.physical_size != (w, h) {
            self.physical_size = (w, h);
            self.swapchain_dirty = true;
        }
        self.scale = safe_scale;
        self.viewport = Vec2::new(
            (w as f32 / safe_scale).max(1.0),
            (h as f32 / safe_scale).max(1.0),
        );
        let _ = self
            .runtime
            .sync_physical_viewport(Vec2::new(w as f32, h as f32), safe_scale);
        self.runtime.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        self.dirty = true;
    }

    fn sync_wall_clock(&mut self) {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_clock_sync)
            .as_secs_f64();
        self.last_clock_sync = now;
        self.runtime.sync_wall_clock(dt);
    }

    pub fn handle_platform_event(
        &mut self,
        window: &NativeWindow,
        event: &PlatformEvent,
    ) -> ThemeEditorEventOutcome {
        let mut outcome = ThemeEditorEventOutcome::default();
        match event {
            PlatformEvent::Resized(extent) | PlatformEvent::RecreateSwapchain(extent) => {
                let was_min = self.minimized;
                self.minimized = extent.width == 0 || extent.height == 0 || window.is_minimized();
                if self.minimized != was_min {
                    outcome.minimized_changed = true;
                }
                if !self.minimized {
                    self.resize(extent.width, extent.height, window.scale_factor() as f32);
                    outcome.needs_redraw = true;
                }
            }
            PlatformEvent::ScaleFactorChanged(scale_factor) => {
                let size = window.inner_size();
                self.resize(size.width, size.height, *scale_factor as f32);
                outcome.needs_redraw = true;
            }
            PlatformEvent::Focused(focused) => {
                let was_min = self.minimized;
                self.minimized = window.is_minimized();
                if self.minimized != was_min {
                    outcome.minimized_changed = true;
                }
                let _ = self.runtime.set_window_focused(*focused);
                if *focused {
                    self.dirty = true;
                    outcome.needs_redraw = true;
                }
            }
            PlatformEvent::RedrawRequested => {
                self.dirty = true;
                outcome.needs_redraw = true;
            }
            PlatformEvent::CursorMoved { x, y } => {
                self.sync_wall_clock();
                let effective_scale = self.runtime.context().effective_scale().max(0.5);
                self.pointer = Vec2::new(*x as f32 / effective_scale, *y as f32 / effective_scale);
                let dirty = self.runtime.pointer_move(self.pointer);
                if dirty != DirtyFlags::NONE {
                    self.dirty = true;
                    outcome.needs_redraw = true;
                }
            }
            PlatformEvent::MouseInput {
                state: input_state,
                button,
                ..
            } => {
                self.sync_wall_clock();
                if let Some(btn) = crate::window_host_core::translate_pointer_button(*button) {
                    if *input_state == ButtonState::Pressed {
                        self.runtime.pointer_down(self.pointer, btn);
                    } else {
                        self.runtime.pointer_up(self.pointer, btn);
                    }
                    self.dirty = true;
                    outcome.needs_redraw = true;
                }
            }
            PlatformEvent::MouseWheel {
                delta_x, delta_y, ..
            } => {
                self.sync_wall_clock();
                let _ = self
                    .runtime
                    .wheel(self.pointer, Vec2::new(*delta_x as f32, *delta_y as f32));
                self.dirty = true;
                outcome.needs_redraw = true;
            }
            PlatformEvent::KeyInput {
                state: input_state,
                key,
                repeat,
                ..
            } => {
                let pressed = *input_state == ButtonState::Pressed;
                let modifiers = crate::window_host_core::translate_modifiers(self.modifiers);
                let _ = crate::window_host_core::dispatch_platform_key_input(
                    &mut self.runtime,
                    key,
                    pressed,
                    modifiers,
                    *repeat,
                );
                self.dirty = true;
                outcome.needs_redraw = true;
            }
            PlatformEvent::ModifiersChanged(modifiers) => {
                self.modifiers = *modifiers;
                let translated = crate::window_host_core::translate_modifiers(*modifiers);
                let dirty = self.runtime.notify_modifiers_changed(translated);
                if dirty != DirtyFlags::NONE {
                    self.dirty = true;
                    outcome.needs_redraw = true;
                }
            }
            PlatformEvent::Ime(ime) => {
                match ime {
                    ImeEvent::Preedit(text, selection) => {
                        self.runtime.ime(crate::ImeUpdate {
                            enabled: true,
                            preedit: text.clone(),
                            cursor_range: *selection,
                            commit: None,
                            cancelled: false,
                        });
                    }
                    ImeEvent::Commit(text) => {
                        self.runtime.ime(crate::ImeUpdate {
                            enabled: false,
                            preedit: String::new(),
                            cursor_range: None,
                            commit: Some(text.clone()),
                            cancelled: false,
                        });
                    }
                    ImeEvent::Disabled => {
                        self.runtime.ime(crate::ImeUpdate {
                            enabled: false,
                            preedit: String::new(),
                            cursor_range: None,
                            commit: None,
                            cancelled: true,
                        });
                    }
                    ImeEvent::Enabled => {}
                }
                self.dirty = true;
                outcome.needs_redraw = true;
            }
            PlatformEvent::CloseRequested => {
                let _ = self.runtime.dispatch(AppEvent::CloseRequested);
                self.dirty = true;
                outcome.needs_redraw = true;
            }
            _ => {}
        }

        let commands = self.runtime.drain_window_commands();
        for cmd in commands {
            match cmd {
                WindowCommand::Close => {
                    outcome.close_requested = true;
                }
                WindowCommand::Minimize => {
                    window.set_minimized(true);
                    if !self.minimized {
                        self.minimized = true;
                        outcome.minimized_changed = true;
                    }
                }
                WindowCommand::StartDrag => {
                    let _ = window.drag_window();
                }
                _ => {}
            }
        }

        let ime_needed = self.runtime.is_ime_allowed();
        if self.ime_allowed != Some(ime_needed) {
            self.ime_allowed = Some(ime_needed);
            window.set_ime_allowed(ime_needed);
        }

        outcome
    }

    pub fn render(&mut self) -> Result<(), String> {
        if self.minimized {
            return Ok(());
        }
        let safe_theme = resolve_safe_editor_theme_kind(self.host_theme);
        let prev_theme = self.runtime.context().theme;
        enforce_safe_editor_theme_on_context(self.runtime.context_mut(), safe_theme);
        if prev_theme != safe_theme {
            let _ = self.runtime.set_theme(safe_theme);
        }
        let next_locale = self.bridge.host_env().locale;
        if self.locale != next_locale || self.runtime.context().locale() != next_locale {
            self.locale = next_locale;
            self.runtime.context_mut().set_locale_enum(next_locale);
            self.runtime.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }

        let report = self.runtime.frame(1.0 / 60.0);
        let theme_lut = safe_theme_lut(self.host_theme);

        let (target_w, target_h) = (self.physical_size.0.max(1), self.physical_size.1.max(1));
        if self.swapchain_dirty || self.swapchain.extent() != (target_w, target_h) {
            let present = PresentConfig::from_sync_mode(
                &self.renderer.gpu.enabled_device_extensions,
                unbound_gpu::PresentSyncMode::Auto,
            )
            .with_composite_alpha(CompositeAlphaMode::Opaque);
            self.swapchain
                .recreate(
                    &self.renderer.gpu,
                    &self.surface,
                    target_w,
                    target_h,
                    &present,
                )
                .map_err(|err| format!("theme editor window swapchain recreate failed: {err:?}"))?;
            let (actual_w, actual_h) = self.swapchain.extent();
            let _ = self.renderer.ensure_depth_size(actual_w, actual_h);
            self.swapchain_dirty = false;
        }

        let _ = self.renderer.write_theme_lut(&theme_lut);
        self.renderer.clear_inspector_params();
        self.renderer.clear_compare_diff_params();
        if !report.atlas_uploads.is_empty() {
            self.atlases
                .upload_batch(&self.renderer.gpu, &report.atlas_uploads)
                .map_err(|err| format!("theme editor window atlas upload failed: {err:?}"))?;
        }
        self.renderer.wait_for_previous_frame().map_err(|err| {
            format!("theme editor window wait_for_previous_frame failed: {err:?}")
        })?;

        match self.swapchain.acquire_outcome(500_000_000) {
            Ok(AcquireOutcome::Ready { image, suboptimal }) => {
                if suboptimal {
                    self.swapchain_dirty = true;
                }
                self.scene_generation = self.scene_generation.wrapping_add(1).max(1);
                let (actual_w, actual_h) = self.swapchain.extent();
                let camera = Camera::ui((actual_w as f32, actual_h as f32), self.scale);
                let (scene_data, _) = self.runtime.scene_and_render_captures_mut();
                let scene = SceneUpload {
                    primitives: &scene_data.primitives,
                    transforms: &scene_data.transforms,
                    clips: &scene_data.clips,
                    payloads: &scene_data.payloads,
                    generation: self.scene_generation,
                    camera,
                    key_prefix: (PassLayer::Ui as u64) << 56,
                    dirty_ranges: &[],
                    aux_changed: true,
                    backdrops: &[],
                    canvas_camera: None,
                    canvas_primitive_count: 0,
                };
                self.renderer.set_clear_alpha(1.0);
                let present_damage = match self.renderer.render_into_swapchain_ring(
                    &scene,
                    &mut self.swapchain,
                    &image,
                    None,
                ) {
                    Ok((_, dmg)) => dmg,
                    Err(err) => {
                        self.swapchain_dirty = true;
                        return Err(format!("theme editor window render failed: {err:?}"));
                    }
                };
                self.runtime.sync_icon_atlas_page_sizes(&self.atlases);
                match self.swapchain.present_outcome_with_damage(
                    &self.renderer.gpu,
                    image.index,
                    image.render_finished,
                    present_damage,
                ) {
                    Ok(unbound_gpu::surface::PresentOutcome::Optimal) => {
                        self.dirty = false;
                        Ok(())
                    }
                    Ok(unbound_gpu::surface::PresentOutcome::Recreate) => {
                        self.swapchain_dirty = true;
                        self.dirty = false;
                        Ok(())
                    }
                    Err(err) => {
                        self.swapchain_dirty = true;
                        Err(format!("theme editor window present failed: {err:?}"))
                    }
                }
            }
            Ok(AcquireOutcome::OutOfDate) => {
                self.swapchain_dirty = true;
                self.dirty = true;
                Ok(())
            }
            Err(err) => {
                self.swapchain_dirty = true;
                Err(format!("theme editor window acquire failed: {err:?}"))
            }
        }
    }

    pub fn destroy(mut self) {
        self.bridge.set_editor_open(false);
        let _ = self.renderer.wait_for_previous_frame();
        self.atlases.free();
        self.swapchain.destroy(&self.renderer.gpu);
        self.surface.destroy(&self.renderer.gpu);
        self.renderer.destroy();
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Color;
    use unbound_theme::{ThemeMeta, Token, resolve_theme_file};
    use unbound_widgets::WidgetStyleDefaults;

    use super::*;

    #[test]
    fn theme_editor_window_config_uses_borderless_owned_defaults() {
        let owner = WindowId(42);
        let cfg = theme_editor_window_config("主窗口", Some(owner));
        assert_eq!(cfg.width, THEME_EDITOR_WINDOW_DEFAULT_WIDTH);
        assert_eq!(cfg.height, THEME_EDITOR_WINDOW_DEFAULT_HEIGHT);
        assert_eq!(cfg.min_width, THEME_EDITOR_WINDOW_MIN_WIDTH);
        assert_eq!(cfg.min_height, THEME_EDITOR_WINDOW_MIN_HEIGHT);
        assert!(!cfg.decorations);
        assert_eq!(cfg.owner, Some(owner));
        assert_eq!(cfg.title, "主题编辑器 - 主窗口");
    }

    #[test]
    fn theme_editor_window_title_handles_empty_host_title() {
        assert_eq!(format_theme_editor_window_title("   "), "主题编辑器");
        assert_eq!(
            format_theme_editor_window_title("Showcase"),
            "主题编辑器 - Showcase"
        );
    }

    #[test]
    fn safe_theme_isolation_uses_default_set_only() {
        for kind in [ThemeKind::Light, ThemeKind::Dark, ThemeKind::HighContrast] {
            let expected = ThemeSet::default_set().palette(kind).clone();
            assert_eq!(safe_theme_palette(kind), expected);
            assert_eq!(resolve_safe_editor_theme_kind(kind), kind);
        }
    }

    #[test]
    fn dirty_flags_mapping_preserves_paint_theme_and_layout() {
        assert_eq!(
            theme_dirty_flags_to_app_dirty_flags(ThemeDirtyFlags::NONE),
            DirtyFlags::NONE
        );
        let visual = theme_dirty_flags_to_app_dirty_flags(ThemeDirtyFlags::VISUAL_UNIFORM);
        assert!(visual.contains(DirtyFlags::THEME_LUT));
        assert!(visual.contains(DirtyFlags::PAINT));
        assert!(!visual.contains(DirtyFlags::LAYOUT));

        let layout = theme_dirty_flags_to_app_dirty_flags(ThemeDirtyFlags::LAYOUT_METRICS);
        assert!(layout.contains(DirtyFlags::LAYOUT));
        assert!(layout.contains(DirtyFlags::PAINT));
    }

    #[test]
    fn bridge_synchronizes_open_close_env_and_host_updates() {
        let initial = ThemeFile::new(ThemeMeta::default());
        let env = ThemeEditorHostEnv {
            host_theme: ThemeKind::Dark,
            host_title: "Demo".to_owned(),
            ..ThemeEditorHostEnv::default()
        };
        let bridge = ThemeEditorBridge::new(initial.clone(), env.clone());
        assert!(!bridge.is_editor_open());
        assert!(bridge.keep_host_active_preview());

        bridge.request_open();
        assert!(bridge.take_open_request());
        assert!(!bridge.take_open_request());

        bridge.set_editor_open(true);
        assert!(bridge.is_editor_open());

        let mut next_env = env;
        next_env.host_theme = ThemeKind::Light;
        assert!(bridge.sync_host_environment(next_env.clone()));
        assert!(!bridge.sync_host_environment(next_env));
        assert_eq!(bridge.host_env().host_theme, ThemeKind::Light);

        bridge.set_keep_host_active_preview(false);
        assert!(!bridge.keep_host_active_preview());

        let (resolved, _) = resolve_theme_file(
            &initial,
            &ThemeSet::default_set(),
            ThemeEditorHostEnv::default().resolve_context(),
        );
        bridge.publish_host_update(ThemeEditorHostUpdate {
            resolved,
            dirty_flags: ThemeDirtyFlags::VISUAL_UNIFORM,
            committed_file: None,
        });
        assert!(bridge.take_host_update().is_some());
        assert!(bridge.take_host_update().is_none());
    }

    #[test]
    fn apply_resolved_theme_updates_context_without_touching_safe_theme() {
        let mut ctx = AppContext::new(Vec2::new(460.0, 760.0));
        let base_dark = safe_theme_palette(ThemeKind::Dark);
        let (mut resolved, _) = resolve_theme_file(
            &ThemeFile::new(ThemeMeta::default()),
            &ThemeSet::default_set(),
            ThemeEditorHostEnv::default().resolve_context(),
        );
        resolved
            .palette
            .set_color(Token::SURFACE, Color::new(0.11, 0.22, 0.33, 1.0));

        let flags =
            apply_resolved_theme_to_context(&mut ctx, &resolved, ThemeDirtyFlags::VISUAL_UNIFORM);
        assert!(flags.contains(DirtyFlags::THEME_LUT));
        assert!(flags.contains(DirtyFlags::PAINT));
        assert!(!flags.contains(DirtyFlags::LAYOUT));
        assert!(!ctx.take_pending_dirty_flags().contains(DirtyFlags::LAYOUT));
        assert_eq!(
            ctx.custom_palettes().map(|p| p.dark.color(Token::SURFACE)),
            Some(Color::new(0.11, 0.22, 0.33, 1.0))
        );
        assert_eq!(safe_theme_palette(ThemeKind::Dark), base_dark);
    }

    #[test]
    fn apply_resolved_theme_syncs_accessors_widget_bridge_and_dirty_flags() {
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        ctx.set_widget_style_defaults(Arc::new(
            WidgetStyleDefaults::new().with_button(StylePatch::new().with_bg(Token::custom(9))),
        ));
        let _ = ctx.take_pending_dirty_flags();

        let (mut resolved, _) = resolve_theme_file(
            &ThemeFile::new(ThemeMeta::default()),
            &ThemeSet::default_set(),
            ThemeEditorHostEnv::default().resolve_context(),
        );
        resolved.surface.tab_active_style = unbound_theme::TabActiveStyle::TranslucentAccentBorder;
        resolved.surface.border_width = 2.0;
        resolved.metrics.preset = unbound_theme::FloatingSpacingPreset::Compact;
        resolved.metrics.bar_h = 44.0;
        resolved.metrics.bar_outer_radius = 12.0;
        resolved.metrics.panel_outer_radius = 16.0;

        let visual_flags =
            apply_resolved_theme_to_context(&mut ctx, &resolved, ThemeDirtyFlags::VISUAL_UNIFORM);
        assert!(visual_flags.contains(DirtyFlags::THEME_LUT));
        assert!(visual_flags.contains(DirtyFlags::PAINT));
        assert!(!visual_flags.contains(DirtyFlags::LAYOUT));
        let pending_visual = ctx.take_pending_dirty_flags();
        assert!(!pending_visual.contains(DirtyFlags::LAYOUT));

        assert!(ctx.resolved_theme().is_some());
        assert_eq!(ctx.floating_metrics(), resolved.metrics);
        assert_eq!(ctx.floating_surface(), resolved.surface);
        assert_eq!(
            ctx.tab_active_style(),
            unbound_theme::TabActiveStyle::TranslucentAccentBorder
        );
        assert_eq!(
            ctx.density_metrics(),
            unbound_theme::SectionDensity::Compact
        );
        assert_eq!(
            ctx.surface_recipe(unbound_theme::SurfaceRole::Overlay),
            unbound_theme::SurfaceRecipe::resolve(
                ctx.theme(),
                resolved.surface.effective_style,
                unbound_theme::SurfaceRole::Overlay,
                ctx.transparency_enabled(),
            )
        );

        let panel_patch = ctx.widget_style(unbound_widgets::WidgetStyleKind::FloatingPanel);
        assert_eq!(panel_patch.border_width, Some(2.0));
        assert_eq!(panel_patch.radius, Some(16.0));
        let bar_patch = ctx.widget_style(unbound_widgets::WidgetStyleKind::CanvasToolbar);
        assert_eq!(bar_patch.height, Some(44.0));
        assert_eq!(bar_patch.radius, Some(12.0));
        assert_eq!(
            ctx.widget_style(unbound_widgets::WidgetStyleKind::Button)
                .bg,
            Some(Token::custom(9))
        );

        resolved.surface.tab_active_style = unbound_theme::TabActiveStyle::AdaptiveMonochrome;
        resolved.metrics.bar_h = 48.0;
        let geom_flags = apply_resolved_theme_to_context(
            &mut ctx,
            &resolved,
            ThemeDirtyFlags::GEOMETRY_PAINT | ThemeDirtyFlags::PIPELINE_MATERIAL,
        );
        assert!(geom_flags.contains(DirtyFlags::CHROME_PAINT));
        assert!(geom_flags.contains(DirtyFlags::THEME_LUT));
        assert!(!geom_flags.contains(DirtyFlags::LAYOUT));
        let pending_geom = ctx.take_pending_dirty_flags();
        assert!(pending_geom.contains(DirtyFlags::CHROME_PAINT));
        assert!(!pending_geom.contains(DirtyFlags::LAYOUT));
        assert_eq!(
            ctx.tab_active_style(),
            unbound_theme::TabActiveStyle::AdaptiveMonochrome
        );
        assert_eq!(
            ctx.widget_style(unbound_widgets::WidgetStyleKind::CanvasToolbar)
                .height,
            Some(48.0)
        );
        assert_eq!(
            ctx.widget_style(unbound_widgets::WidgetStyleKind::Button)
                .bg,
            Some(Token::custom(9))
        );

        let layout_flags =
            apply_resolved_theme_to_context(&mut ctx, &resolved, ThemeDirtyFlags::LAYOUT_METRICS);
        assert!(layout_flags.contains(DirtyFlags::LAYOUT));
        assert!(ctx.take_pending_dirty_flags().contains(DirtyFlags::LAYOUT));
    }

    #[test]
    fn enforce_safe_editor_theme_clears_overrides_and_applies_l2_solid_degradation() {
        let mut ctx = AppContext::new(Vec2::new(460.0, 760.0));
        let (resolved, _) = resolve_theme_file(
            &ThemeFile::new(ThemeMeta::default()),
            &ThemeSet::default_set(),
            ThemeEditorHostEnv::default().resolve_context(),
        );
        let _ =
            apply_resolved_theme_to_context(&mut ctx, &resolved, ThemeDirtyFlags::VISUAL_UNIFORM);
        assert!(ctx.resolved_theme().is_some());
        assert!(ctx.custom_palettes().is_some());
        assert!(ctx.widget_style_defaults().is_some());

        enforce_safe_editor_theme_on_context(&mut ctx, ThemeKind::HighContrast);
        assert!(ctx.resolved_theme().is_none());
        assert!(ctx.custom_palettes().is_none());
        assert!(ctx.widget_style_defaults().is_none());
        assert_eq!(ctx.theme(), ThemeKind::HighContrast);
        assert_eq!(ctx.surface_style(), SurfaceStyle::Solid);
        assert_eq!(ctx.floating_surface().effective_style, SurfaceStyle::Solid);

        ctx.set_surface_style(SurfaceStyle::Acrylic);
        ctx.set_transparency_enabled(false);
        enforce_safe_editor_theme_on_context(&mut ctx, ThemeKind::Dark);
        assert_eq!(ctx.theme(), ThemeKind::Dark);
        assert_eq!(ctx.surface_style(), SurfaceStyle::Solid);
        assert_eq!(ctx.floating_surface().effective_style, SurfaceStyle::Solid);
    }

    #[test]
    fn theme_editor_window_title_and_config_respect_locale() {
        let owner = WindowId(99);
        assert_eq!(
            format_theme_editor_window_title_for_locale("   ", Locale::ZhCn),
            "主题编辑器"
        );
        assert_eq!(
            format_theme_editor_window_title_for_locale("Showcase", Locale::ZhCn),
            "主题编辑器 - Showcase"
        );
        assert_eq!(
            format_theme_editor_window_title_for_locale("   ", Locale::EnUs),
            "Theme Editor"
        );
        assert_eq!(
            format_theme_editor_window_title_for_locale("Showcase", Locale::EnUs),
            "Theme Editor - Showcase"
        );

        let en_cfg =
            theme_editor_window_config_for_locale("Main Window", Some(owner), Locale::EnUs);
        assert_eq!(en_cfg.title, "Theme Editor - Main Window");
        assert_eq!(en_cfg.owner, Some(owner));
    }

    #[test]
    fn bridge_synchronizes_host_locale_and_increments_generation() {
        let initial = ThemeFile::new(ThemeMeta::default());
        let env = ThemeEditorHostEnv {
            locale: Locale::ZhCn,
            ..ThemeEditorHostEnv::default()
        };
        let bridge = ThemeEditorBridge::new(initial, env.clone());
        let gen0 = bridge.host_env_generation();
        assert_eq!(bridge.host_env().locale, Locale::ZhCn);

        let mut next = env;
        next.locale = Locale::EnUs;
        assert!(bridge.sync_host_environment(next.clone()));
        assert_eq!(bridge.host_env().locale, Locale::EnUs);
        assert!(bridge.host_env_generation() > gen0);
        assert!(!bridge.sync_host_environment(next));
    }
}
