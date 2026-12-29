mod assets;
mod focus;
mod form;
pub mod motion;
mod overlay;
mod scroll;
mod window;

pub(crate) use window::millis;

use crate::AppEvent;
use crate::CaptureRequest;
use crate::DataDragRequest;
use crate::EdgeAutoScrollLease;
use crate::ItemReorderDragRequest;
use crate::LogicalViewportArea;
use crate::MarqueeDragRequest;
use crate::Modifiers;
use crate::ScrollCommand;
use crate::SharedAppWaker;
use crate::TabHitTarget;
use crate::ViewportPassOp;
use crate::WindowClosePolicy;
use crate::WindowCommand;
use crate::canvas_camera::CanvasCamera2D;
use crate::clipboard_screenshot::ContextMenuScreenshotPolicy;
use crate::date_time::DateTimeFormatSettings;
use crate::date_time::ResolvedDateTimeFormat;
use crate::date_time::SystemDateTimeFormat;
use crate::i18n::I18nBundle;
use crate::multi_window::WindowGeometry;
use crate::scale_osd;
use crate::scheduler::TimerRequest;
use crate::scheduler::TimerToken;
use crate::state_store::WidgetStateStore;
use crate::tray::ManagedTrayHost;
use crossbeam_channel::Sender;
use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;
use std::cell::Cell;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use unbound_input::CursorKind;
use unbound_input::TextInputMode;
use unbound_input::{FocusCause, FocusId, FocusVisualPolicy, ScopeId};
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_platform::ClipboardProvider;
use unbound_platform::WindowBackdropMaterial;
use unbound_theme::ThemeKind;
use unbound_widgets::PerformanceMonitorCorner;
use unbound_widgets::PerformanceSnapshot;
use unbound_workspace::ActiveDragKind;
use unbound_workspace::GlobalDragState;

#[derive(Clone)]
pub struct AppContext {
    pub viewport: Vec2,
    pub theme: ThemeKind,
    pub follow_system_theme: bool,
    pub(crate) performance_snapshot: PerformanceSnapshot,
    pub(crate) frame_pacing_config: unbound_platform::FramePacingConfig,
    pub(crate) pending_frame_pacing_config: Option<unbound_platform::FramePacingConfig>,
    pub(crate) pending_interactive_notify: bool,
    pub(crate) frame_pacing_telemetry: unbound_platform::FramePacingTelemetry,
    pub(crate) frame_headroom: unbound_platform::FrameHeadroomSnapshot,
    pub(crate) pending_custom_metrics: Vec<(String, String, Option<String>)>,
    pub(crate) pending_clear_custom_metrics: bool,
    pub(crate) pending_perf_visible: Option<bool>,
    pub(crate) perf_monitor_visible: bool,
    pub(crate) pending_perf_corner: Option<PerformanceMonitorCorner>,
    pub(crate) pending_perf_click_through: Option<bool>,
    pub devtools_open: bool,
    pub devtools_policy: unbound_devtools::DevToolsPolicy,
    pub(crate) pending_devtools_policy: Option<unbound_devtools::DevToolsPolicy>,
    pub context_menu_screenshot_policy: ContextMenuScreenshotPolicy,
    pub(crate) pending_context_menu_screenshot_policy: Option<ContextMenuScreenshotPolicy>,
    pub(crate) pending_devtools_toggle: bool,
    pub(crate) pending_devtools_pick: bool,
    pub(crate) pending_devtools_inspect_at: Option<Vec2>,
    pub(crate) devtools_layout_snapshot: unbound_devtools::DevToolsLayoutSnapshot,
    pub(crate) pending_devtools_layout_snapshot: Option<unbound_devtools::DevToolsLayoutSnapshot>,
    pub preset: unbound_theme::ProductPreset,
    pub accent: unbound_theme::AccentBrand,
    pub(crate) custom_palettes: Option<unbound_theme::CustomPaletteSet>,
    pub(crate) custom_palette_revision: u64,
    pub(crate) stashed_preset: Option<unbound_theme::ProductPreset>,
    pub(crate) stashed_accent: Option<unbound_theme::AccentBrand>,
    pub(crate) resolved_theme: Option<Arc<unbound_theme::ResolvedTheme>>,
    pub(crate) widget_style_defaults: Option<Arc<unbound_widgets::WidgetStyleDefaults>>,
    pub system_accent: Option<unbound_math::Color>,
    pub os_system_accent: Option<unbound_math::Color>,
    pub os_dark_mode: bool,
    pub os_transparency_enabled: bool,
    pub follow_system_accent: bool,
    pub motion_policy: unbound_anim::MotionPolicy,
    pub loading_feedback_policy: unbound_theme::LoadingFeedbackPolicy,
    pub theme_transition: unbound_theme::ThemeTransitionConfig,
    pub theme_transition_remaining_secs: f32,
    pub window_maximized: bool,
    pub window_focused: bool,
    pub window_active: bool,
    pub force_active_appearance: bool,
    pub window_minimized: bool,
    pub window_visible: bool,
    pub window_always_on_top: bool,
    pub(crate) window_backdrop: Option<WindowBackdropMaterial>,
    pub(crate) pending_backdrop: Option<Option<WindowBackdropMaterial>>,
    pub(crate) backdrop_strength: f32,
    pub(crate) pending_backdrop_strength: Option<f32>,
    pub backdrop_active: bool,
    pub transparency_enabled: bool,
    pub surface_style: unbound_theme::SurfaceStyle,
    pub corner_settings: unbound_theme::CornerSettings,
    pub(crate) outline_settings: unbound_theme::OutlineSettings,
    pub tab_sizing: unbound_theme::TabSizingSettings,
    pub background_settings: unbound_theme::BackgroundSettings,
    pub(crate) pending_corner_preference: Option<unbound_platform::WindowCornerPreference>,
    pub active_title_bar_height: f32,
    pub active_caption_buttons_width: f32,
    pub window_fullscreen: bool,
    pub window_occluded: bool,
    pub supports_global_window_positioning: bool,
    pub os_scale: f32,
    pub ui_scale: f32,
    pub(crate) physical_viewport: Vec2,
    pub scale_osd_remaining: f32,
    pub(crate) scale_osd: scale_osd::ManagedScaleOsd,
    pub i18n: Rc<RefCell<I18nBundle>>,
    pub(crate) date_time_format_settings: DateTimeFormatSettings,
    pub(crate) system_date_time_format: SystemDateTimeFormat,
    pub(crate) resolved_date_time_format: ResolvedDateTimeFormat,
    pub cjk_family: Option<&'static str>,
    pub ui_font_family: Option<String>,
    pub cjk_font_family: Option<String>,
    pub mono_font_family: Option<String>,
    pub font_scale: f32,
    pub(crate) focused_id: Option<FocusId>,
    pub(crate) focus_visual_active: bool,
    pub(crate) focus_visual_policy: FocusVisualPolicy,
    pub(crate) pending_focus_visual_policy: Option<FocusVisualPolicy>,
    pub(crate) single_click_cooldown_ms: u32,
    pub(crate) pending_single_click_cooldown_ms: Option<u32>,
    pub(crate) drag_guard_config: unbound_workspace::DragGuardConfig,
    pub(crate) pending_drag_guard_config: Option<unbound_workspace::DragGuardConfig>,
    pub(crate) focused_scope_ancestors: Vec<ScopeId>,
    pub(crate) focused_text_input_mode: TextInputMode,
    pub hovered: Option<u64>,
    pub hovered_ancestors: Vec<u64>,
    pub pressed: Option<u64>,
    pub pressed_ancestors: Vec<u64>,
    pub cursor: CursorKind,
    pub pointer: Vec2,
    pub modifiers: Modifiers,
    pub time: f64,
    pub request_focus: Option<(u64, FocusCause)>,
    pub request_blur: bool,
    pub pending_landmark_cycle: Option<bool>,
    pub(crate) request_cancel_drag: bool,
    pub(crate) request_capture: Option<CaptureRequest>,
    pub(crate) edge_autoscroll: Option<EdgeAutoScrollLease>,
    pub(crate) edge_autoscroll_request: Option<Option<EdgeAutoScrollLease>>,
    pub(crate) active_drag_kind: ActiveDragKind,
    pub(crate) global_drag_state: GlobalDragState,
    pub(crate) marquee_drag_request: Option<MarqueeDragRequest>,
    pub(crate) item_reorder_drag_request: Option<ItemReorderDragRequest>,
    pub(crate) data_drag_requests: Vec<DataDragRequest>,
    pub(crate) last_drag_consumed_by_widget: bool,
    pub request_bring_into_view: Option<u64>,
    pub(crate) widget_state: Rc<RefCell<WidgetStateStore>>,
    pub(crate) timer_requests: Vec<TimerRequest>,
    pub(crate) timer_cancels: Vec<TimerToken>,
    pub(crate) timer_tokens: Rc<Cell<u64>>,
    pub(crate) async_sender: Option<Sender<AppEvent>>,
    pub(crate) waker: SharedAppWaker,
    pub(crate) scroll_consumed: Vec2,
    pub(crate) event_target: Option<u64>,
    pub(crate) key_repeat: bool,
    pub(crate) clipboard: Rc<RefCell<Box<dyn ClipboardProvider>>>,
    pub text_settings: Option<unbound_text::TextRenderSettings>,
    pub canvas_camera: Option<CanvasCamera2D>,
    pub(crate) pending_window_commands: Vec<WindowCommand>,
    pub(crate) tab_close_requests: Rc<RefCell<FxHashMap<u64, TabHitTarget>>>,
    pub(crate) tab_add_requests: Rc<RefCell<FxHashSet<u64>>>,
    pub(crate) tab_add_dropdown_requests: Rc<RefCell<FxHashMap<u64, Rect>>>,
    pub(crate) tab_list_dropdown_requests: Rc<RefCell<FxHashMap<u64, Rect>>>,
    pub(crate) tab_action_requests: Rc<RefCell<FxHashMap<u64, (u64, Rect)>>>,
    pub(crate) tab_context_targets: Rc<RefCell<FxHashMap<u64, TabHitTarget>>>,
    pub(crate) context_menu_activated: Rc<RefCell<FxHashMap<u64, Vec<usize>>>>,
    pub(crate) scroll_areas: Rc<RefCell<Vec<unbound_widgets::ScrollableArea>>>,
    pub(crate) logical_viewports: Rc<RefCell<Vec<LogicalViewportArea>>>,
    pub(crate) window_id: unbound_platform::WindowId,
    pub(crate) window_outer_bounds: unbound_platform::ScreenRect,
    pub(crate) window_normal_bounds: Option<unbound_platform::ScreenRect>,
    pub(crate) native_hwnd: Option<isize>,
    pub(crate) monitor_id: Option<u64>,
    pub(crate) ime_preedit_active: bool,
    pub(crate) all_window_geometries: Arc<Vec<WindowGeometry>>,
    pub(crate) monitor_work_areas: Arc<Vec<unbound_platform::MonitorWorkArea>>,
    pub(crate) dock_drop_enabled: bool,
    pub(crate) scroll_commands: Vec<ScrollCommand>,
    pub(crate) tray_host: Rc<RefCell<ManagedTrayHost>>,
    pub(crate) window_close_policy: WindowClosePolicy,
    pub(crate) overlay_nodes: Rc<RefCell<FxHashSet<u64>>>,
    pub(crate) overlay_rects: Rc<RefCell<Vec<Rect>>>,
    pub(crate) hover_preview_suppressed: bool,
    pub(crate) mounted_widget_keys: Rc<RefCell<FxHashSet<u64>>>,
    pub(crate) layout_parent_keys: Rc<RefCell<FxHashMap<u64, u64>>>,
    pub(crate) layout_widget_rects: Rc<RefCell<FxHashMap<u64, Rect>>>,
    pub(crate) text_input_key_context: bool,
    pub(crate) widget_consumed: bool,
    pub(crate) pointer_propagation_stopped: bool,
    pub(crate) custom_viewport_slots: FxHashMap<unbound_gpu::ViewportId, u32>,
    pub(crate) pending_viewport_render_scales: Vec<(unbound_gpu::ViewportId, f32)>,
    pub(crate) pending_viewport_pass_ops: Vec<ViewportPassOp>,
    pub(crate) pending_dirty: Cell<crate::DirtyFlags>,
    pub(crate) animation_requested: Cell<bool>,
}

impl AppContext {
    pub fn set_resolved_theme(&mut self, resolved: Arc<unbound_theme::ResolvedTheme>) {
        self.set_resolved_theme_with_dirty(
            resolved,
            crate::DirtyFlags::THEME_LUT | crate::DirtyFlags::CHROME_PAINT,
        );
    }

    pub(crate) fn set_resolved_theme_with_dirty(
        &mut self,
        resolved: Arc<unbound_theme::ResolvedTheme>,
        dirty: crate::DirtyFlags,
    ) {
        self.resolved_theme = Some(resolved);
        if dirty != crate::DirtyFlags::NONE {
            self.mark_pending_dirty(dirty);
        }
    }

    pub fn clear_resolved_theme(&mut self) -> bool {
        if self.resolved_theme.take().is_none() {
            return false;
        }
        self.mark_pending_dirty(crate::DirtyFlags::THEME_LUT | crate::DirtyFlags::CHROME_PAINT);
        true
    }

    pub(crate) fn set_widget_style_defaults_with_dirty(
        &mut self,
        defaults: Arc<unbound_widgets::WidgetStyleDefaults>,
        dirty: crate::DirtyFlags,
    ) {
        self.widget_style_defaults = Some(defaults);
        if dirty != crate::DirtyFlags::NONE {
            self.mark_pending_dirty(dirty);
        }
    }

    #[must_use]
    pub fn resolved_theme(&self) -> Option<&Arc<unbound_theme::ResolvedTheme>> {
        self.resolved_theme.as_ref()
    }

    #[must_use]
    pub fn floating_metrics(&self) -> unbound_theme::FloatingMetrics {
        if let Some(resolved) = &self.resolved_theme {
            return resolved.metrics;
        }
        unbound_theme::FloatingMetrics::resolve(
            unbound_theme::FloatingMetricsInput::default(),
            self.corner_context(),
            self.effective_scale(),
        )
    }

    #[must_use]
    pub fn floating_surface(&self) -> unbound_theme::ResolvedFloatingSurface {
        let a11y = unbound_theme::AccessibilityContext::new(self.theme, self.transparency_enabled);
        let base = if let Some(resolved) = &self.resolved_theme {
            resolved.surface
        } else {
            let preset = unbound_theme::FloatingTintPreset::default();
            let recipe = preset.recipe(self.theme);
            recipe.resolve(
                preset,
                self.theme,
                self.surface_style,
                self.transparency_enabled,
            )
        };
        if a11y.forces_solid() {
            let mut diagnostics = unbound_theme::ThemeDiagnostics::new();
            unbound_theme::apply_l2_accessibility_degradation(base, a11y, &mut diagnostics)
        } else {
            base
        }
    }

    #[must_use]
    pub fn tab_active_style(&self) -> unbound_theme::TabActiveStyle {
        self.resolved_theme
            .as_ref()
            .map(|resolved| resolved.surface.tab_active_style)
            .or_else(|| {
                self.widget_style_defaults
                    .as_ref()
                    .and_then(|defaults| defaults.tab_active_style())
            })
            .unwrap_or_default()
    }

    #[must_use]
    pub fn surface_recipe(&self, role: unbound_theme::SurfaceRole) -> unbound_theme::SurfaceRecipe {
        let effective_style = self
            .resolved_theme
            .as_ref()
            .map_or(self.surface_style, |resolved| {
                resolved.surface.effective_style
            });
        unbound_theme::SurfaceRecipe::resolve(
            self.theme,
            effective_style,
            role,
            self.transparency_enabled,
        )
    }

    #[must_use]
    pub fn resolved_surface(
        &self,
        role: unbound_theme::SurfaceRole,
    ) -> unbound_theme::ResolvedSurface {
        let base = if let Some(resolved) = &self.resolved_theme {
            resolved.surface_for(role)
        } else {
            unbound_theme::ResolvedSurface::resolve(
                self.theme,
                self.surface_style,
                role,
                self.transparency_enabled,
            )
        };
        let a11y = unbound_theme::AccessibilityContext::new(self.theme, self.transparency_enabled);
        if a11y.forces_solid() {
            base.apply_a11y_degradation(self.theme, self.transparency_enabled)
        } else {
            base
        }
    }

    #[must_use]
    pub fn resolved_surfaces(&self) -> unbound_theme::ResolvedSurfaces {
        unbound_theme::ResolvedSurfaces {
            card: self.resolved_surface(unbound_theme::SurfaceRole::Card),
            panel: self.resolved_surface(unbound_theme::SurfaceRole::Panel),
            overlay: self.resolved_surface(unbound_theme::SurfaceRole::Overlay),
            dialog: self.resolved_surface(unbound_theme::SurfaceRole::Dialog),
        }
    }

    #[must_use]
    pub fn resolved_density(&self) -> unbound_theme::ResolvedDensity {
        if let Some(resolved) = &self.resolved_theme {
            return resolved.density;
        }
        unbound_theme::ResolvedDensity::default()
    }

    #[must_use]
    pub fn theme_widget_style(
        &self,
        kind: unbound_theme::ThemeWidgetKind,
    ) -> unbound_theme::ResolvedWidgetStylePatch {
        self.resolved_theme
            .as_ref()
            .map_or(unbound_theme::ResolvedWidgetStylePatch::EMPTY, |resolved| {
                resolved.widget_style(kind)
            })
    }

    #[must_use]
    pub fn widget_style(
        &self,
        kind: unbound_widgets::WidgetStyleKind,
    ) -> unbound_widgets::StylePatch {
        let defaults_patch = self
            .widget_style_defaults
            .as_ref()
            .map_or(unbound_widgets::StylePatch::EMPTY, |defaults| {
                defaults.get(kind)
            });
        let Some(resolved) = &self.resolved_theme else {
            return defaults_patch;
        };
        let theme_patch =
            resolved_widget_patch_to_style_patch(resolved.widget_style(widget_kind_to_theme(kind)));
        if theme_patch.is_empty() {
            defaults_patch
        } else {
            theme_patch.merge(defaults_patch)
        }
    }

    #[must_use]
    pub fn density_metrics(&self) -> unbound_theme::SectionDensity {
        if let Some(resolved) = &self.resolved_theme
            && resolved.density != unbound_theme::ResolvedDensity::default()
        {
            return resolved.density.section_density;
        }
        match self.floating_metrics().preset {
            unbound_theme::FloatingSpacingPreset::UltraCompact
            | unbound_theme::FloatingSpacingPreset::Compact => {
                unbound_theme::SectionDensity::Compact
            }
            unbound_theme::FloatingSpacingPreset::Standard
            | unbound_theme::FloatingSpacingPreset::Relaxed => {
                unbound_theme::SectionDensity::Balanced
            }
            unbound_theme::FloatingSpacingPreset::Airy
            | unbound_theme::FloatingSpacingPreset::Spacious => {
                unbound_theme::SectionDensity::Spacious
            }
        }
    }
}

const fn widget_kind_to_theme(
    kind: unbound_widgets::WidgetStyleKind,
) -> unbound_theme::ThemeWidgetKind {
    match kind {
        unbound_widgets::WidgetStyleKind::Button => unbound_theme::ThemeWidgetKind::Button,
        unbound_widgets::WidgetStyleKind::Checkbox => unbound_theme::ThemeWidgetKind::Checkbox,
        unbound_widgets::WidgetStyleKind::Switch => unbound_theme::ThemeWidgetKind::Switch,
        unbound_widgets::WidgetStyleKind::Radio => unbound_theme::ThemeWidgetKind::Radio,
        unbound_widgets::WidgetStyleKind::Segmented => unbound_theme::ThemeWidgetKind::Segmented,
        unbound_widgets::WidgetStyleKind::Progress => unbound_theme::ThemeWidgetKind::Progress,
        unbound_widgets::WidgetStyleKind::Card => unbound_theme::ThemeWidgetKind::Card,
        unbound_widgets::WidgetStyleKind::TextInput => unbound_theme::ThemeWidgetKind::TextInput,
        unbound_widgets::WidgetStyleKind::Tabs => unbound_theme::ThemeWidgetKind::Tabs,
        unbound_widgets::WidgetStyleKind::FloatingPanel => {
            unbound_theme::ThemeWidgetKind::FloatingPanel
        }
        unbound_widgets::WidgetStyleKind::CanvasToolbar => {
            unbound_theme::ThemeWidgetKind::CanvasToolbar
        }
    }
}

const fn resolved_widget_patch_to_style_patch(
    patch: unbound_theme::ResolvedWidgetStylePatch,
) -> unbound_widgets::StylePatch {
    unbound_widgets::StylePatch {
        bg: patch.bg,
        bg_hover: patch.bg_hover,
        bg_pressed: patch.bg_pressed,
        bg_disabled: patch.bg_disabled,
        bg_checked: patch.bg_checked,
        fg: patch.fg,
        fg_hover: patch.fg_hover,
        fg_disabled: patch.fg_disabled,
        border: patch.border,
        border_hover: patch.border_hover,
        border_disabled: patch.border_disabled,
        border_selected: patch.border_selected,
        accent: patch.accent,
        track: patch.track,
        thumb: patch.thumb,
        thumb_on: patch.thumb_on,
        thumb_disabled: patch.thumb_disabled,
        focus_ring: patch.focus_ring,
        radius: patch.radius,
        border_width: patch.border_width,
        padding_x: patch.padding_x,
        padding_y: patch.padding_y,
        height: patch.height,
        size: patch.size,
    }
    .sanitized()
}

impl core::fmt::Debug for AppContext {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("AppContext")
            .field("viewport", &self.viewport)
            .field("theme", &self.theme)
            .field("focused_id", &self.focused_id)
            .field("focus_visual_active", &self.focus_visual_active)
            .field("focused_text_input_mode", &self.focused_text_input_mode)
            .field("hovered", &self.hovered)
            .field("hovered_ancestors", &self.hovered_ancestors)
            .field("pressed", &self.pressed)
            .field("pressed_ancestors", &self.pressed_ancestors)
            .field("cursor", &self.cursor)
            .field("pointer", &self.pointer)
            .field("modifiers", &self.modifiers)
            .field("time", &self.time)
            .field("widget_state", &self.widget_state)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_theme::{
        AccessibilityContext, CornerContext, ResolvedDensity, SurfaceRole, SurfaceStyle,
        ThemeDensityPatch, ThemeDensityPreset, ThemeFile, ThemeMeta, ThemeResolveContext, ThemeSet,
        ThemeSurfacePatch, ThemeWidgetKind, ThemeWidgetStylePatch, Token, resolve_theme_file,
    };

    fn dark_resolve_ctx() -> ThemeResolveContext {
        ThemeResolveContext::new(
            AccessibilityContext::new(ThemeKind::Dark, true),
            CornerContext::default(),
            1.0,
        )
    }

    #[test]
    fn app_context_consumes_generalized_surfaces_widgets_and_density_ssot() {
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        assert_eq!(ctx.resolved_density(), ResolvedDensity::default());
        assert_eq!(
            ctx.theme_widget_style(ThemeWidgetKind::Dialog),
            unbound_theme::ResolvedWidgetStylePatch::EMPTY
        );

        ctx.set_widget_style_defaults(Arc::new(
            unbound_widgets::WidgetStyleDefaults::new().with_button(
                unbound_widgets::StylePatch::new()
                    .with_bg(Token::custom(2))
                    .with_padding_x(14.0),
            ),
        ));

        let mut file = ThemeFile::new(ThemeMeta::new("m3-t3-ssot", "M3-T3 SSOT"));
        file.surfaces.card = Some(ThemeSurfacePatch {
            surface_style: Some(SurfaceStyle::Solid),
            border_width: Some(1.5),
            ..ThemeSurfacePatch::default()
        });
        file.surfaces.dialog = Some(ThemeSurfacePatch {
            surface_style: Some(SurfaceStyle::Flat),
            border_width: Some(2.0),
            ..ThemeSurfacePatch::default()
        });
        file.surfaces.panel = Some(ThemeSurfacePatch {
            surface_style: Some(SurfaceStyle::Translucent),
            surface_opacity: Some(0.82),
            ..ThemeSurfacePatch::default()
        });
        file.widgets.insert(
            "button".to_owned(),
            ThemeWidgetStylePatch {
                bg: Some("ACCENT".to_owned()),
                radius: Some(10.0),
                ..ThemeWidgetStylePatch::default()
            },
        );
        file.widgets.insert(
            "dialog".to_owned(),
            ThemeWidgetStylePatch {
                bg: Some("SURFACE_RAISED".to_owned()),
                radius: Some(14.0),
                ..ThemeWidgetStylePatch::default()
            },
        );
        file.widgets.insert(
            "slider".to_owned(),
            ThemeWidgetStylePatch {
                track: Some("OUTLINE".to_owned()),
                thumb: Some("ACCENT".to_owned()),
                height: Some(24.0),
                ..ThemeWidgetStylePatch::default()
            },
        );
        file.density = ThemeDensityPatch {
            preset: Some(ThemeDensityPreset::Comfortable),
            control_height: Some(38.0),
            card_padding: Some(22.0),
            ..ThemeDensityPatch::default()
        };

        let (resolved, _) = resolve_theme_file(&file, &ThemeSet::default_set(), dark_resolve_ctx());
        let _ = ctx.take_pending_dirty_flags();
        ctx.set_resolved_theme(Arc::new(resolved.clone()));

        let dirty = ctx.take_pending_dirty_flags();
        assert!(dirty.contains(crate::DirtyFlags::THEME_LUT));
        assert!(dirty.contains(crate::DirtyFlags::CHROME_PAINT));
        assert!(!dirty.contains(crate::DirtyFlags::LAYOUT));

        let surfaces = ctx.resolved_surfaces();
        assert_eq!(surfaces.card, resolved.surfaces.card);
        assert_eq!(surfaces.panel, resolved.surfaces.panel);
        assert_eq!(surfaces.overlay, resolved.surfaces.overlay);
        assert_eq!(surfaces.dialog, resolved.surfaces.dialog);
        assert_eq!(ctx.resolved_surface(SurfaceRole::Card).border_width, 1.5);
        assert_eq!(
            ctx.resolved_surface(SurfaceRole::Dialog).effective_style,
            SurfaceStyle::Flat
        );

        let button_patch = ctx.widget_style(unbound_widgets::WidgetStyleKind::Button);
        assert_eq!(button_patch.bg, Some(Token::ACCENT));
        assert_eq!(button_patch.radius, Some(10.0));
        assert_eq!(button_patch.padding_x, Some(14.0));

        let dialog_patch = ctx.theme_widget_style(ThemeWidgetKind::Dialog);
        assert_eq!(dialog_patch.bg, Some(Token::SURFACE_RAISED));
        assert_eq!(dialog_patch.radius, Some(14.0));
        let slider_patch = ctx.theme_widget_style(ThemeWidgetKind::Slider);
        assert_eq!(slider_patch.track, Some(Token::OUTLINE));
        assert_eq!(slider_patch.thumb, Some(Token::ACCENT));
        assert_eq!(slider_patch.height, Some(24.0));

        let density = ctx.resolved_density();
        assert_eq!(density.preset, ThemeDensityPreset::Comfortable);
        assert_eq!(density.control_height, 38.0);
        assert_eq!(density.card_padding, 22.0);
        assert_eq!(
            ctx.density_metrics(),
            unbound_theme::SectionDensity::Spacious
        );
    }

    #[test]
    fn resolved_surfaces_enforce_l2_a11y_degradation_across_all_roles() {
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        let mut file = ThemeFile::new(ThemeMeta::new("m3-t3-a11y", "M3-T3 A11y"));
        file.surfaces.overlay = Some(ThemeSurfacePatch {
            surface_style: Some(SurfaceStyle::Acrylic),
            blur_radius: Some(32.0),
            surface_opacity: Some(0.65),
            ..ThemeSurfacePatch::default()
        });
        file.surfaces.panel = Some(ThemeSurfacePatch {
            surface_style: Some(SurfaceStyle::Acrylic),
            blur_radius: Some(24.0),
            surface_opacity: Some(0.70),
            ..ThemeSurfacePatch::default()
        });
        let (resolved, _) = resolve_theme_file(&file, &ThemeSet::default_set(), dark_resolve_ctx());
        ctx.set_resolved_theme(Arc::new(resolved));

        ctx.set_theme(ThemeKind::HighContrast);
        let hc_surfaces = ctx.resolved_surfaces();
        for role in SurfaceRole::ALL {
            let s = hc_surfaces.get(role);
            assert_eq!(s.effective_style, SurfaceStyle::Solid);
            assert_eq!(s.blur_radius, 0.0);
            assert_eq!(s.fill_opacity, 1.0);
        }

        ctx.set_theme(ThemeKind::Dark);
        ctx.set_transparency_enabled(false);
        let opaque_surfaces = ctx.resolved_surfaces();
        for role in SurfaceRole::ALL {
            let s = opaque_surfaces.get(role);
            assert_eq!(s.effective_style, SurfaceStyle::Solid);
            assert_eq!(s.blur_radius, 0.0);
            assert_eq!(s.fill_opacity, 1.0);
        }
    }
}
