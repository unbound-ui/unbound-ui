use crate::AppContext;
use crate::AppEvent;
use crate::AppEventSender;
use crate::CaptureRequest;
use crate::DataDragRequest;
use crate::DragProxyContent;
use crate::ItemReorderDragRequest;
use crate::MarqueeDragRequest;
use crate::Modifiers;
use crate::SharedAppWaker;
use crate::TabHitTarget;
use crate::TreeViewScrollSync;
use crate::ViewportPassOp;
use crate::WindowClosePolicy;
use crate::WindowCommand;
use crate::canvas_camera::CanvasCamera2D;
use crate::clipboard_screenshot::ContextMenuScreenshotPolicy;
use crate::compute_title_bar_safe_insets;
use crate::date_time::DateTimeFormatSettings;
use crate::date_time::ResolvedDateTimeFormat;
use crate::default_frame_pacing_telemetry;
use crate::i18n::I18nBundle;
use crate::i18n::LayoutDirection;
use crate::i18n::Locale;
use crate::multi_window::WindowGeometry;
use crate::performance::PendingCustomMetricOp;
use crate::scale_osd;
use crate::scale_osd::ScaleOsdButton;
use crate::scale_osd::ScaleOsdConfig;
use crate::scale_osd::ScaleOsdFrame;
use crate::scheduler::TimerRequest;
use crate::scheduler::TimerToken;
use crate::state_store::WidgetStateStore;
use crate::tray::ManagedTrayHost;
use crate::tray::TrayCustomMenuRequest;
use crate::tray::TrayMenuPresentationOutcome;
use crate::tray::TrayMenuPresentationPolicy;
use crate::tray::TrayMenuRequestId;
use crossbeam_channel::Sender;
use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;
use std::cell::Cell;
use std::cell::RefCell;
use std::cell::RefMut;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use unbound_abi::Edges;
use unbound_input::CursorKind;
use unbound_input::CustomCursorId;
use unbound_input::FocusVisualPolicy;
use unbound_input::TextInputMode;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_platform::WindowBackdropMaterial;
use unbound_platform::WindowRegion;
use unbound_platform::{ClipboardProvider, MemoryClipboard};
use unbound_theme::ThemeKind;
use unbound_widgets::CustomMetric;
use unbound_widgets::PerformanceMonitorCorner;
use unbound_widgets::PerformanceSnapshot;
use unbound_workspace::ActiveDragKind;
use unbound_workspace::DragConflict;
use unbound_workspace::DragGuardPhase;
use unbound_workspace::DragPayloadSummary;
use unbound_workspace::DropEffect;
use unbound_workspace::GlobalDragState;

impl AppContext {
    pub fn set_frame_pacing_config(&mut self, config: unbound_platform::FramePacingConfig) {
        self.frame_pacing_config = config;
        self.pending_frame_pacing_config = Some(config);
    }

    #[must_use]
    pub const fn frame_pacing_config(&self) -> unbound_platform::FramePacingConfig {
        self.frame_pacing_config
    }

    pub fn notify_interactive(&mut self) {
        self.pending_interactive_notify = true;
    }

    #[must_use]
    pub const fn frame_pacing_telemetry(&self) -> unbound_platform::FramePacingTelemetry {
        self.frame_pacing_telemetry
    }

    #[must_use]
    pub const fn frame_headroom(&self) -> unbound_platform::FrameHeadroomSnapshot {
        self.frame_headroom
    }

    pub(crate) fn take_pending_frame_pacing_config(
        &mut self,
    ) -> Option<unbound_platform::FramePacingConfig> {
        self.pending_frame_pacing_config.take()
    }

    pub fn take_pending_interactive_notify(&mut self) -> bool {
        core::mem::take(&mut self.pending_interactive_notify)
    }

    pub(crate) fn sync_frame_pacing_telemetry(
        &mut self,
        telemetry: unbound_platform::FramePacingTelemetry,
    ) {
        self.frame_pacing_telemetry = telemetry;
    }

    pub(crate) fn sync_frame_headroom(
        &mut self,
        headroom: unbound_platform::FrameHeadroomSnapshot,
    ) {
        self.frame_headroom = headroom;
    }

    pub(crate) fn sync_initial_frame_pacing_config(
        &mut self,
        config: unbound_platform::FramePacingConfig,
    ) {
        if self.pending_frame_pacing_config.is_none() {
            self.frame_pacing_config = config;
        }
    }

    pub fn set_canvas_camera(&mut self, camera: Option<CanvasCamera2D>) {
        self.canvas_camera = camera;
    }

    #[must_use]
    pub const fn canvas_camera(&self) -> Option<CanvasCamera2D> {
        self.canvas_camera
    }

    #[must_use]
    pub const fn title_bar_height(&self) -> f32 {
        self.active_title_bar_height
    }

    #[must_use]
    pub const fn caption_buttons_width(&self) -> f32 {
        self.active_caption_buttons_width
    }

    #[must_use]
    pub fn title_bar_safe_insets(&self) -> Edges {
        compute_title_bar_safe_insets(
            self.active_title_bar_height,
            self.active_caption_buttons_width,
            self.i18n.borrow().direction(),
        )
    }

    #[must_use]
    pub const fn viewport(&self) -> Rect {
        Rect::new(0.0, 0.0, self.viewport.x, self.viewport.y)
    }

    #[must_use]
    pub fn content_rect(&self) -> Rect {
        Rect::new(
            0.0,
            self.active_title_bar_height,
            self.viewport.x,
            (self.viewport.y - self.active_title_bar_height).max(0.0),
        )
    }

    #[must_use]
    pub fn layout_direction(&self) -> LayoutDirection {
        self.i18n.borrow().direction()
    }

    pub fn set_layout_direction(&mut self, direction: LayoutDirection) {
        self.i18n
            .borrow_mut()
            .set_rtl_override(Some(direction == LayoutDirection::Rtl));
    }

    #[must_use]
    pub const fn scale(&self) -> f32 {
        self.os_scale
    }

    #[must_use]
    pub const fn ui_scale(&self) -> f32 {
        self.ui_scale
    }

    #[must_use]
    pub const fn theme(&self) -> ThemeKind {
        self.theme
    }

    pub fn set_theme(&mut self, theme: ThemeKind) {
        if self.theme != theme {
            self.theme = theme;
            self.mark_pending_dirty(crate::DirtyFlags::THEME_LUT);
        }
    }

    pub fn toggle_theme(&mut self) {
        let next = match self.theme {
            ThemeKind::Dark => ThemeKind::Light,
            ThemeKind::Light | ThemeKind::HighContrast => ThemeKind::Dark,
        };
        self.set_theme(next);
    }

    #[must_use]
    pub const fn is_backdrop_active(&self) -> bool {
        self.backdrop_active
    }

    #[must_use]
    pub const fn system_accent(&self) -> Option<unbound_math::Color> {
        self.system_accent
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.window_active
    }

    #[must_use]
    pub const fn force_active_appearance(&self) -> bool {
        self.force_active_appearance
    }

    #[must_use]
    pub const fn effective_window_active(&self) -> bool {
        self.window_active || self.force_active_appearance
    }

    pub fn set_force_active_appearance(&mut self, force: bool) {
        if self.force_active_appearance != force {
            self.force_active_appearance = force;
            self.mark_pending_dirty(crate::DirtyFlags::CHROME_PAINT);
        }
    }

    #[must_use]
    pub const fn is_maximized(&self) -> bool {
        self.window_maximized
    }

    #[must_use]
    pub fn clipboard_sequence_number(&self) -> u64 {
        unbound_platform::clipboard::SystemClipboard::sequence_number()
    }

    pub(crate) fn mark_pending_dirty(&self, flags: crate::DirtyFlags) {
        self.pending_dirty
            .set(self.pending_dirty.get().merge(flags));
    }

    #[must_use]
    pub fn pending_dirty(&self) -> crate::DirtyFlags {
        self.pending_dirty.get()
    }

    #[must_use]
    pub fn take_pending_dirty_flags(&self) -> crate::DirtyFlags {
        self.pending_dirty.replace(crate::DirtyFlags::NONE)
    }

    #[must_use]
    pub fn take_pending_dirty(&self) -> bool {
        self.take_pending_dirty_flags() != crate::DirtyFlags::NONE
    }

    #[must_use]
    pub fn new(viewport: Vec2) -> Self {
        let date_time_format_settings = DateTimeFormatSettings::default();
        let system_date_time_format = crate::date_time::probe_system_date_time_format();
        let resolved_date_time_format = ResolvedDateTimeFormat::resolve(
            date_time_format_settings,
            Locale::EnUs,
            system_date_time_format.clone(),
        );
        Self {
            viewport,
            theme: ThemeKind::Dark,
            follow_system_theme: true,
            performance_snapshot: PerformanceSnapshot::default(),
            frame_pacing_config: unbound_platform::FramePacingConfig::default(),
            pending_frame_pacing_config: None,
            pending_interactive_notify: false,
            frame_pacing_telemetry: default_frame_pacing_telemetry(),
            frame_headroom: unbound_platform::FrameHeadroomSnapshot::default_const(),
            pending_custom_metrics: Vec::new(),
            pending_perf_visible: None,
            perf_monitor_visible: false,
            pending_perf_corner: None,
            pending_perf_click_through: None,
            devtools_open: false,
            devtools_policy: unbound_devtools::DevToolsPolicy::Enabled,
            pending_devtools_policy: None,
            context_menu_screenshot_policy: ContextMenuScreenshotPolicy::default(),
            pending_context_menu_screenshot_policy: None,
            pending_devtools_toggle: false,
            pending_devtools_pick: false,
            pending_devtools_inspect_at: None,
            devtools_layout_snapshot: unbound_devtools::DevToolsState::new().layout_snapshot(),
            pending_devtools_layout_snapshot: None,
            preset: unbound_theme::ProductPreset::Win11,
            accent: unbound_theme::AccentBrand::Blue,
            custom_palettes: None,
            custom_palette_revision: 0,
            stashed_preset: None,
            stashed_accent: None,
            resolved_theme: None,
            widget_style_defaults: None,
            system_accent: None,
            os_system_accent: unbound_platform::read_system_accent_color(),
            os_dark_mode: unbound_platform::system_prefers_dark_mode().unwrap_or(true),
            os_transparency_enabled: unbound_platform::system_prefers_transparency()
                .unwrap_or(true),
            follow_system_accent: true,
            motion_policy: unbound_anim::MotionPolicy::new(
                unbound_platform::prefers_reduced_motion(),
                1.0,
            ),
            loading_feedback_policy: unbound_theme::LoadingFeedbackPolicy::default(),
            theme_transition: unbound_theme::ThemeTransitionConfig::default(),
            theme_transition_remaining_secs: 0.0,
            window_maximized: false,
            window_focused: true,
            window_active: true,
            force_active_appearance: false,
            window_minimized: false,
            window_visible: true,
            window_always_on_top: false,
            window_backdrop: None,
            pending_backdrop: None,
            backdrop_strength: unbound_backdrop::DEFAULT_BACKDROP_STRENGTH,
            pending_backdrop_strength: None,
            backdrop_active: false,
            transparency_enabled: true,
            surface_style: unbound_theme::SurfaceStyle::Acrylic,
            corner_settings: unbound_theme::CornerSettings::default(),
            outline_settings: unbound_theme::OutlineSettings::default(),
            tab_sizing: unbound_theme::TabSizingSettings::default(),
            background_settings: unbound_theme::BackgroundSettings::default(),
            pending_corner_preference: None,
            active_title_bar_height: 0.0,
            active_caption_buttons_width: 0.0,
            window_fullscreen: false,
            window_occluded: false,
            supports_global_window_positioning:
                unbound_platform::FloatingWindowCapabilities::current_platform()
                    .supports_global_positioning,
            os_scale: 1.0,
            ui_scale: 1.0,
            physical_viewport: viewport,
            scale_osd_remaining: 0.0,
            scale_osd: scale_osd::ManagedScaleOsd::new(),
            i18n: Rc::new(RefCell::new(I18nBundle::with_locale(Locale::EnUs))),
            date_time_format_settings,
            system_date_time_format,
            resolved_date_time_format,
            cjk_family: None,
            ui_font_family: None,
            cjk_font_family: None,
            mono_font_family: None,
            font_scale: 1.0,
            focused_id: None,
            focus_visual_active: false,
            focus_visual_policy: FocusVisualPolicy::Auto,
            pending_focus_visual_policy: None,
            single_click_cooldown_ms: 0,
            pending_single_click_cooldown_ms: None,
            drag_guard_config: unbound_workspace::DragGuardConfig::default(),
            pending_drag_guard_config: None,
            focused_scope_ancestors: Vec::new(),
            focused_text_input_mode: TextInputMode::None,
            hovered: None,
            hovered_ancestors: Vec::new(),
            pressed: None,
            pressed_ancestors: Vec::new(),
            cursor: CursorKind::Default,
            pointer: Vec2::ZERO,
            modifiers: Modifiers::default(),
            time: 0.0,
            request_focus: None,
            request_blur: false,
            pending_landmark_cycle: None,
            request_cancel_drag: false,
            request_capture: None,
            edge_autoscroll: None,
            edge_autoscroll_request: None,
            active_drag_kind: ActiveDragKind::None,
            global_drag_state: GlobalDragState::new(),
            marquee_drag_request: None,
            item_reorder_drag_request: None,
            data_drag_requests: Vec::new(),
            last_drag_consumed_by_widget: false,
            request_bring_into_view: None,
            widget_state: Rc::new(RefCell::new(WidgetStateStore::new())),
            timer_requests: Vec::new(),
            timer_cancels: Vec::new(),
            timer_tokens: Rc::new(Cell::new(0)),
            async_sender: None,
            waker: SharedAppWaker::new(),
            scroll_consumed: Vec2::ZERO,
            event_target: None,
            key_repeat: false,
            clipboard: Rc::new(RefCell::new(Box::new(MemoryClipboard::new()))),
            text_settings: None,
            canvas_camera: None,
            pending_window_commands: Vec::new(),
            tab_close_requests: Rc::new(RefCell::new(FxHashMap::default())),
            tab_add_requests: Rc::new(RefCell::new(FxHashSet::default())),
            tab_add_dropdown_requests: Rc::new(RefCell::new(FxHashMap::default())),
            tab_list_dropdown_requests: Rc::new(RefCell::new(FxHashMap::default())),
            tab_action_requests: Rc::new(RefCell::new(FxHashMap::default())),
            tab_context_targets: Rc::new(RefCell::new(FxHashMap::default())),
            context_menu_activated: Rc::new(RefCell::new(FxHashMap::default())),
            scroll_areas: Rc::new(RefCell::new(Vec::new())),
            logical_viewports: Rc::new(RefCell::new(Vec::new())),
            window_id: unbound_platform::WindowId(0),
            window_outer_bounds: unbound_platform::ScreenRect::new(
                0,
                0,
                viewport.x.round().max(1.0) as u32,
                viewport.y.round().max(1.0) as u32,
            ),
            window_normal_bounds: None,
            native_hwnd: None,
            monitor_id: None,
            ime_preedit_active: false,
            all_window_geometries: Arc::new(Vec::new()),
            monitor_work_areas: Arc::new(Vec::new()),
            dock_drop_enabled: true,
            scroll_commands: Vec::new(),
            tray_host: Rc::new(RefCell::new(ManagedTrayHost::new())),
            window_close_policy: WindowClosePolicy::default(),
            overlay_nodes: Rc::new(RefCell::new(FxHashSet::default())),
            overlay_rects: Rc::new(RefCell::new(Vec::new())),
            hover_preview_suppressed: false,
            mounted_widget_keys: Rc::new(RefCell::new(FxHashSet::default())),
            layout_parent_keys: Rc::new(RefCell::new(FxHashMap::default())),
            layout_widget_rects: Rc::new(RefCell::new(FxHashMap::default())),
            text_input_key_context: false,
            widget_consumed: false,
            pointer_propagation_stopped: false,
            custom_viewport_slots: FxHashMap::default(),
            pending_viewport_render_scales: Vec::new(),
            pending_viewport_pass_ops: Vec::new(),
            pending_dirty: Cell::new(crate::DirtyFlags::NONE),
            animation_requested: Cell::new(false),
        }
    }

    pub fn set_text_settings(&mut self, settings: unbound_text::TextRenderSettings) {
        self.text_settings = Some(settings);
    }

    pub fn set_clipboard(&mut self, provider: Box<dyn ClipboardProvider>) {
        *self.clipboard.borrow_mut() = provider;
    }

    #[must_use]
    pub fn clipboard_get(&self) -> Option<String> {
        self.clipboard.borrow_mut().read_text().ok().flatten()
    }

    pub fn clipboard_set(&self, text: &str) {
        let _ = self.clipboard.borrow_mut().write_text(text);
    }

    pub fn clipboard_clear(&self) {
        let _ = self.clipboard.borrow_mut().clear();
    }

    pub fn try_clipboard_get(&self) -> Result<Option<String>, String> {
        self.clipboard
            .borrow_mut()
            .read_text()
            .map_err(|err| err.to_string())
    }

    pub fn try_clipboard_set(&self, text: &str) -> Result<(), String> {
        self.clipboard
            .borrow_mut()
            .write_text(text)
            .map_err(|err| err.to_string())
    }

    pub fn try_clipboard_clear(&self) -> Result<(), String> {
        self.clipboard
            .borrow_mut()
            .clear()
            .map_err(|err| err.to_string())
    }

    pub fn use_state<T: Default + Send + Sync + 'static>(&self, key: u64) -> RefMut<'_, T> {
        RefMut::map(self.widget_state.borrow_mut(), |store| store.entry(key))
    }

    #[must_use]
    pub fn state_store(&self) -> core::cell::Ref<'_, WidgetStateStore> {
        self.widget_state.borrow()
    }

    pub fn state_store_mut(&self) -> RefMut<'_, WidgetStateStore> {
        self.widget_state.borrow_mut()
    }

    #[must_use]
    pub const fn native_hwnd(&self) -> Option<isize> {
        self.native_hwnd
    }

    #[must_use]
    pub const fn monitor_id(&self) -> Option<u64> {
        self.monitor_id
    }

    #[must_use]
    pub fn is_hovered(&self, key: u64) -> bool {
        self.hovered == Some(key) || self.hovered_ancestors.contains(&key)
    }

    #[must_use]
    pub fn is_pressed(&self, key: u64) -> bool {
        self.pressed == Some(key) || self.pressed_ancestors.contains(&key)
    }

    #[must_use]
    pub fn is_hovered_in_subtree(&self, root_key: u64) -> bool {
        if root_key == 0 {
            return false;
        }
        let Some(mut cur) = self.hovered else {
            return false;
        };
        if cur == root_key {
            return true;
        }
        let parents = self.layout_parent_keys.borrow();
        let mut steps = 0usize;
        while steps < 256 {
            let Some(&parent) = parents.get(&cur) else {
                return false;
            };
            if parent == root_key {
                return true;
            }
            if parent == cur {
                return false;
            }
            cur = parent;
            steps += 1;
        }
        false
    }

    #[must_use]
    pub fn widget_rect(&self, key: u64) -> Option<Rect> {
        self.layout_widget_rects.borrow().get(&key).copied()
    }

    #[must_use]
    pub fn is_tree_row_label_truncated(&self, tree_key: u64, row_key: u64) -> bool {
        self.widget_state
            .borrow()
            .get::<TreeViewScrollSync>(tree_key)
            .is_some_and(|sync| sync.truncated_row_labels.contains(&row_key))
    }

    #[must_use]
    pub fn i18n(&self) -> core::cell::Ref<'_, I18nBundle> {
        self.i18n.borrow()
    }

    pub fn i18n_mut(&mut self) -> RefMut<'_, I18nBundle> {
        self.i18n.borrow_mut()
    }

    #[must_use]
    pub fn locale(&self) -> Locale {
        self.i18n.borrow().active_locale_enum()
    }

    pub fn set_locale(&mut self, locale: impl Into<String>) {
        self.i18n.borrow_mut().set_locale(locale);
        let _ = self.recompute_date_time_format();
    }

    pub fn set_cjk_family(&mut self, family: Option<&'static str>) {
        self.cjk_family = family;
    }

    pub fn set_cjk_family_for_locale(&mut self, tag: &str) {
        self.cjk_family = unbound_text::cjk_family_for_locale(tag);
    }

    pub fn set_locale_enum(&mut self, locale: Locale) {
        self.i18n.borrow_mut().set_locale_enum(locale);
        let _ = self.recompute_date_time_format();
    }

    #[must_use]
    pub fn t(&self, key: &str) -> String {
        self.i18n.borrow().t(key).to_owned()
    }

    #[must_use]
    pub fn t_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.i18n.borrow().format(key, args)
    }

    pub fn set_theme_preset(
        &mut self,
        preset: unbound_theme::ProductPreset,
        accent: unbound_theme::AccentBrand,
    ) {
        if self.custom_palettes.is_some() {
            self.stashed_preset = Some(preset);
            self.stashed_accent = Some(accent);
            return;
        }
        self.preset = preset;
        self.accent = accent;
    }

    pub fn set_accent_brand(&mut self, accent: unbound_theme::AccentBrand) {
        if self.custom_palettes.is_some() {
            self.stashed_accent = Some(accent);
            return;
        }
        self.accent = accent;
    }

    pub fn set_custom_palettes(&mut self, palettes: unbound_theme::CustomPaletteSet) {
        self.custom_palettes = Some(palettes);
        self.custom_palette_revision = self.custom_palette_revision.wrapping_add(1);
        self.mark_pending_dirty(crate::DirtyFlags::THEME_LUT);
    }

    pub fn clear_custom_palettes(&mut self) -> bool {
        if self.custom_palettes.take().is_none() {
            return false;
        }
        self.custom_palette_revision = self.custom_palette_revision.wrapping_add(1);
        if let Some(preset) = self.stashed_preset.take() {
            self.preset = preset;
        }
        if let Some(accent) = self.stashed_accent.take() {
            self.accent = accent;
        }
        self.mark_pending_dirty(crate::DirtyFlags::THEME_LUT);
        true
    }

    #[must_use]
    pub fn custom_palettes(&self) -> Option<&unbound_theme::CustomPaletteSet> {
        self.custom_palettes.as_ref()
    }

    #[must_use]
    pub const fn custom_palette_revision(&self) -> u64 {
        self.custom_palette_revision
    }

    pub fn set_widget_style_defaults(
        &mut self,
        defaults: Arc<unbound_widgets::WidgetStyleDefaults>,
    ) {
        self.widget_style_defaults = Some(defaults);
        self.mark_pending_dirty(crate::DirtyFlags::LAYOUT | crate::DirtyFlags::CHROME_PAINT);
    }

    pub fn clear_widget_style_defaults(&mut self) -> bool {
        if self.widget_style_defaults.take().is_none() {
            return false;
        }
        self.mark_pending_dirty(crate::DirtyFlags::LAYOUT | crate::DirtyFlags::CHROME_PAINT);
        true
    }

    #[must_use]
    pub fn widget_style_defaults(&self) -> Option<&Arc<unbound_widgets::WidgetStyleDefaults>> {
        self.widget_style_defaults.as_ref()
    }

    #[must_use]
    pub fn resolve_theme_set(&self) -> unbound_theme::ThemeSet {
        let base_set = unbound_theme::ThemeSet::for_product_with_system_accent(
            self.preset,
            self.accent,
            self.resolved_system_accent(),
        );
        if let Some(custom) = &self.custom_palettes {
            custom.resolve_theme_set(base_set.palette(ThemeKind::HighContrast))
        } else {
            base_set
        }
    }

    #[must_use]
    pub fn active_palette(&self) -> unbound_theme::Palette {
        let base_set = unbound_theme::ThemeSet::for_product_with_system_accent(
            self.preset,
            self.accent,
            self.resolved_system_accent(),
        );
        if let Some(custom) = &self.custom_palettes {
            custom
                .resolve_palette(self.theme, base_set.palette(ThemeKind::HighContrast))
                .clone()
        } else {
            base_set.palette(self.theme).clone()
        }
    }

    pub fn set_system_accent(&mut self, accent: Option<unbound_math::Color>) {
        self.system_accent = accent;
    }

    pub fn set_follow_system_accent(&mut self, follow: bool) {
        self.follow_system_accent = follow;
    }

    #[must_use]
    pub const fn follow_system_accent(&self) -> bool {
        self.follow_system_accent
    }

    #[must_use]
    pub const fn os_system_accent(&self) -> Option<unbound_math::Color> {
        self.os_system_accent
    }

    #[must_use]
    pub const fn os_dark_mode(&self) -> bool {
        self.os_dark_mode
    }

    #[must_use]
    pub const fn os_transparency_enabled(&self) -> bool {
        self.os_transparency_enabled
    }

    #[must_use]
    pub fn resolved_system_accent(&self) -> Option<unbound_math::Color> {
        if let Some(color) = self.system_accent {
            return Some(color);
        }
        if self.follow_system_accent
            && self.preset == unbound_theme::ProductPreset::Win11
            && self.accent == unbound_theme::AccentBrand::Blue
        {
            self.os_system_accent
        } else {
            None
        }
    }

    #[must_use]
    pub fn text_input_value(&self, key: u64) -> Option<String> {
        let store = self.widget_state.borrow();
        if let Some(st) = store.get::<unbound_widgets::TextEditState>(key) {
            Some(st.text().to_owned())
        } else {
            store
                .get::<unbound_widgets::SearchBoxState>(key)
                .map(|st| st.query().to_owned())
        }
    }

    pub fn set_text_input_value(&self, key: u64, text: impl Into<String>) {
        let text = text.into();
        let mut store = self.widget_state.borrow_mut();
        if let Some(st) = store.get_mut::<unbound_widgets::SearchBoxState>(key) {
            if st.edit.text() != text {
                st.edit.set_text_preserving_cursor(&text);
                st.query_seq = st.query_seq.wrapping_add(1);
            }
        } else {
            store.insert_state(key, unbound_widgets::TextEditState::with_text(text));
        }
    }

    #[must_use]
    pub fn search_box_value(&self, key: u64) -> Option<String> {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::SearchBoxState>(key)
            .map(|st| st.query().to_owned())
    }

    pub fn set_search_box_value(&self, key: u64, text: impl Into<String>) {
        let text = text.into();
        let mut store = self.widget_state.borrow_mut();
        let st = store.use_state_or_init::<unbound_widgets::SearchBoxState>(
            key,
            unbound_widgets::SearchBoxState::new,
        );
        if st.edit.text() != text {
            st.edit.set_text_preserving_cursor(&text);
            st.query_seq = st.query_seq.wrapping_add(1);
        }
    }

    #[must_use]
    pub fn path_picker_value(&self, key: u64) -> Option<String> {
        self.text_input_value(unbound_widgets::PathPickerDesc::input_key(key))
    }

    pub fn set_path_picker_value(&self, key: u64, path: impl Into<String>) {
        self.set_text_input_value(unbound_widgets::PathPickerDesc::input_key(key), path);
    }

    pub fn sync_text(&self, key: u64, field: &mut String) -> bool {
        if self.is_focused(key) {
            if let Some(txt) = self.text_input_value(key) {
                if *field != txt {
                    *field = txt;
                    return true;
                }
            }
        }
        false
    }

    #[must_use]
    pub fn select_index(&self, key: u64) -> Option<usize> {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::SelectState>(key)
            .and_then(|st| st.selected)
    }

    pub fn set_select_index(&self, key: u64, selected: Option<usize>) {
        let mut store = self.widget_state.borrow_mut();
        let st = store.entry::<unbound_widgets::SelectState>(key);
        st.selected = selected;
        st.highlighted = selected;
    }

    #[must_use]
    pub fn select_is_open(&self, key: u64) -> bool {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::SelectState>(key)
            .is_some_and(|st| st.open)
    }

    pub fn set_select_open(&self, key: u64, open: bool) {
        let mut store = self.widget_state.borrow_mut();
        let st = store.entry::<unbound_widgets::SelectState>(key);
        st.open = open;
        if !open {
            st.highlighted = None;
        }
    }

    pub fn toggle_select_open(&self, key: u64) {
        let mut store = self.widget_state.borrow_mut();
        let st = store.entry::<unbound_widgets::SelectState>(key);
        st.toggle();
    }

    #[must_use]
    pub fn switch_value(&self, key: u64) -> Option<bool> {
        self.widget_state.borrow().get::<bool>(key).copied()
    }

    pub fn set_switch_value(&self, key: u64, on: bool) {
        self.widget_state.borrow_mut().insert_state(key, on);
    }

    #[must_use]
    pub fn is_mounted_widget(&self, node: u64) -> bool {
        self.mounted_widget_keys.borrow().contains(&node)
    }

    #[must_use]
    pub const fn is_widget_consumed(&self) -> bool {
        self.widget_consumed
    }

    #[must_use]
    pub fn slider_value(&self, key: u64) -> Option<f32> {
        self.widget_state.borrow().get::<f32>(key).copied()
    }

    pub fn set_slider_value(&self, key: u64, value: f32) {
        self.widget_state.borrow_mut().insert_state(key, value);
    }

    pub fn sync_slider(&self, key: u64, field: &mut f32) -> bool {
        if self.pressed == Some(key) || self.is_focused(key) {
            if let Some(val) = self.slider_value(key) {
                if (*field - val).abs() > f32::EPSILON {
                    *field = val;
                    return true;
                }
            }
        }
        false
    }

    #[must_use]
    pub fn number_input_value(&self, key: u64) -> Option<f64> {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::NumberInputState>(key)
            .map(unbound_widgets::NumberInputState::value)
    }

    pub fn set_number_input_value(&self, key: u64, value: f64) {
        self.widget_state
            .borrow_mut()
            .insert_state(key, unbound_widgets::NumberInputState::new(value));
    }

    #[must_use]
    pub fn tab_active(&self, key: u64) -> Option<usize> {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::TabsState>(key)
            .map(|st| st.active)
    }

    pub fn set_tab_active(&self, key: u64, active: usize) {
        let mut store = self.widget_state.borrow_mut();
        let st = store.entry::<unbound_widgets::TabsState>(key);
        st.active = active;
    }

    pub fn take_tab_close_request(&self, key: u64) -> Option<TabHitTarget> {
        self.tab_close_requests.borrow_mut().remove(&key)
    }

    pub fn take_tab_add_request(&self, key: u64) -> bool {
        self.tab_add_requests.borrow_mut().remove(&key)
    }

    pub fn take_tab_add_dropdown_request(&self, key: u64) -> Option<Rect> {
        self.tab_add_dropdown_requests.borrow_mut().remove(&key)
    }

    pub fn take_tab_list_dropdown_request(&self, key: u64) -> Option<Rect> {
        self.tab_list_dropdown_requests.borrow_mut().remove(&key)
    }

    pub fn take_tab_action_request(&self, key: u64) -> Option<(u64, Rect)> {
        self.tab_action_requests.borrow_mut().remove(&key)
    }

    #[must_use]
    pub fn tab_context_target(&self, key: u64) -> Option<TabHitTarget> {
        self.tab_context_targets.borrow().get(&key).copied()
    }

    pub fn take_tab_context_target(&self, key: u64) -> Option<TabHitTarget> {
        self.tab_context_targets.borrow_mut().remove(&key)
    }

    pub(crate) fn record_tab_close_request(&self, key: u64, target: TabHitTarget) {
        self.tab_close_requests.borrow_mut().insert(key, target);
    }

    pub(crate) fn record_tab_add_request(&self, key: u64) {
        self.tab_add_requests.borrow_mut().insert(key);
    }

    pub(crate) fn record_tab_add_dropdown_request(&self, key: u64, anchor: Rect) {
        self.tab_add_dropdown_requests
            .borrow_mut()
            .insert(key, anchor);
    }

    pub(crate) fn record_tab_list_dropdown_request(&self, key: u64, anchor: Rect) {
        self.tab_list_dropdown_requests
            .borrow_mut()
            .insert(key, anchor);
    }

    pub(crate) fn record_tab_action_request(&self, key: u64, action_id: u64, anchor: Rect) {
        self.tab_action_requests
            .borrow_mut()
            .insert(key, (action_id, anchor));
    }

    pub(crate) fn record_tab_context_target(&self, key: u64, target: TabHitTarget) {
        self.tab_context_targets.borrow_mut().insert(key, target);
    }

    pub fn take_context_menu_activated(&self, key: u64) -> Option<usize> {
        self.context_menu_activated
            .borrow_mut()
            .remove(&key)
            .and_then(|path| path.last().copied())
    }

    #[must_use]
    pub fn take_context_menu_activated_path(&self, key: u64) -> Option<Vec<usize>> {
        self.context_menu_activated.borrow_mut().remove(&key)
    }

    pub(crate) fn record_context_menu_activated_path(&self, key: u64, path: Vec<usize>) {
        self.context_menu_activated.borrow_mut().insert(key, path);
    }

    #[must_use]
    pub fn hotkey_input_text(&self, key: u64) -> Option<String> {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::hotkey_input::HotkeyInputState>(key)
            .and_then(unbound_widgets::hotkey_input::HotkeyInputState::formatted_chord)
    }

    pub fn clear_hotkey_input(&self, key: u64, start_recording: bool) {
        let mut store = self.widget_state.borrow_mut();
        let st = store.entry::<unbound_widgets::hotkey_input::HotkeyInputState>(key);
        st.clear();
        st.recording = start_recording;
    }

    #[must_use]
    pub fn autocomplete_value(&self, key: u64) -> Option<String> {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::autocomplete::AutoCompleteState>(key)
            .map(|st| st.query.clone())
    }

    pub fn set_autocomplete_value(&self, key: u64, value: impl Into<String>) {
        let mut store = self.widget_state.borrow_mut();
        let st = store.entry::<unbound_widgets::autocomplete::AutoCompleteState>(key);
        st.query = value.into();
    }

    pub fn set_timeout(
        &mut self,
        after: Duration,
        make: impl FnOnce(TimerToken) -> AppEvent,
    ) -> TimerToken {
        let token = self.allocate_timer();
        self.timer_requests.push(TimerRequest {
            token,
            delay_ms: millis(after),
            period_ms: None,
            event: make(token),
        });
        token
    }

    pub fn set_interval(
        &mut self,
        period: Duration,
        make: impl FnOnce(TimerToken) -> AppEvent,
    ) -> TimerToken {
        let token = self.allocate_timer();
        self.timer_requests.push(TimerRequest {
            token,
            delay_ms: millis(period),
            period_ms: Some(millis(period)),
            event: make(token),
        });
        token
    }

    pub fn cancel_timer(&mut self, token: TimerToken) {
        self.timer_cancels.push(token);
    }

    #[must_use]
    pub const fn event_target(&self) -> Option<u64> {
        self.event_target
    }

    #[must_use]
    pub const fn is_key_repeat(&self) -> bool {
        self.key_repeat
    }

    #[must_use]
    pub fn event_sender(&self) -> Option<AppEventSender> {
        self.async_sender.as_ref().map(|sender| AppEventSender {
            sender: sender.clone(),
            waker: self.waker.clone(),
        })
    }

    #[must_use]
    pub const fn loading_feedback_policy(&self) -> unbound_theme::LoadingFeedbackPolicy {
        self.loading_feedback_policy
    }

    pub fn apply_loading_feedback_settings(
        &mut self,
        settings: &unbound_theme::LoadingFeedbackSettings,
    ) {
        self.loading_feedback_policy = settings.resolve_policy();
    }

    pub fn set_loading_feedback_policy(&mut self, policy: unbound_theme::LoadingFeedbackPolicy) {
        self.loading_feedback_policy = policy.normalized();
    }

    #[must_use]
    pub const fn performance_snapshot(&self) -> &PerformanceSnapshot {
        &self.performance_snapshot
    }

    #[must_use]
    pub const fn performance_monitor_visible(&self) -> bool {
        self.perf_monitor_visible
    }

    pub fn set_performance_monitor_visible(&mut self, visible: bool) {
        self.perf_monitor_visible = visible;
        self.pending_perf_visible = Some(visible);
    }

    pub fn toggle_performance_monitor(&mut self) -> bool {
        let next = !self.perf_monitor_visible;
        self.set_performance_monitor_visible(next);
        next
    }

    pub fn set_performance_monitor_corner(&mut self, corner: PerformanceMonitorCorner) {
        self.pending_perf_corner = Some(corner);
    }

    pub fn set_performance_monitor_click_through(&mut self, click_through: bool) {
        self.pending_perf_click_through = Some(click_through);
    }

    pub fn set_devtools_policy(&mut self, policy: unbound_devtools::DevToolsPolicy) {
        self.devtools_policy = policy;
        self.pending_devtools_policy = Some(policy);
    }

    pub fn set_context_menu_screenshot_policy(&mut self, policy: ContextMenuScreenshotPolicy) {
        self.context_menu_screenshot_policy = policy;
        self.pending_context_menu_screenshot_policy = Some(policy);
    }

    pub fn request_devtools_toggle(&mut self) {
        self.pending_devtools_toggle = true;
    }

    pub fn request_devtools_pick(&mut self) {
        self.pending_devtools_pick = true;
    }

    pub fn request_devtools_inspect_at(&mut self, pos: Vec2) {
        self.pending_devtools_inspect_at = Some(pos);
    }

    #[must_use]
    pub fn devtools_layout_snapshot(&self) -> unbound_devtools::DevToolsLayoutSnapshot {
        self.devtools_layout_snapshot.clone()
    }

    pub fn apply_devtools_layout_snapshot(
        &mut self,
        snapshot: &unbound_devtools::DevToolsLayoutSnapshot,
    ) {
        self.devtools_layout_snapshot = snapshot.clone();
        self.pending_devtools_layout_snapshot = Some(snapshot.clone());
    }

    pub fn upsert_custom_metric(&mut self, metric: CustomMetric) {
        self.pending_custom_metrics
            .push(PendingCustomMetricOp::Upsert(metric));
    }

    pub fn set_custom_metrics_group(
        &mut self,
        group: impl Into<String>,
        metrics: Vec<CustomMetric>,
    ) {
        self.pending_custom_metrics
            .push(PendingCustomMetricOp::SetGroup {
                group: group.into(),
                metrics,
            });
    }

    pub fn remove_custom_metric(&mut self, label: &str) {
        self.pending_custom_metrics
            .push(PendingCustomMetricOp::Remove(label.to_owned()));
    }

    pub fn clear_custom_metric_group(&mut self, group: &str) {
        self.pending_custom_metrics
            .push(PendingCustomMetricOp::ClearGroup(group.to_owned()));
    }

    pub fn set_custom_perf_metric(
        &mut self,
        label: impl Into<String>,
        value: impl Into<String>,
        detail: Option<String>,
    ) {
        let mut metric = CustomMetric::new(label, value);
        if let Some(detail) = detail {
            metric = metric.with_detail(detail);
        }
        self.upsert_custom_metric(metric);
    }

    pub fn clear_custom_perf_metrics(&mut self) {
        self.pending_custom_metrics.clear();
        self.pending_custom_metrics
            .push(PendingCustomMetricOp::ClearAll);
    }

    #[must_use]
    pub fn effective_scale(&self) -> f32 {
        let os = if self.os_scale.is_finite() && self.os_scale > 0.0 {
            self.os_scale
        } else {
            1.0
        };
        let ui = if self.ui_scale.is_finite() && self.ui_scale > 0.0 {
            self.ui_scale
        } else {
            1.0
        };
        (os * ui).clamp(0.5, 4.0)
    }

    #[must_use]
    pub const fn physical_viewport(&self) -> Vec2 {
        self.physical_viewport
    }

    pub fn sync_viewport_from_physical(&mut self) -> Vec2 {
        let scale = self.effective_scale();
        if self.physical_viewport.x > 0.0 && self.physical_viewport.y > 0.0 {
            self.viewport = Vec2::new(
                (self.physical_viewport.x / scale).max(1.0),
                (self.physical_viewport.y / scale).max(1.0),
            );
        }
        self.viewport
    }

    pub fn set_os_scale(&mut self, os_scale: f32) -> f32 {
        let valid = if os_scale.is_finite() && os_scale > 0.0 {
            os_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        self.os_scale = valid;
        self.sync_viewport_from_physical();
        valid
    }

    pub fn set_transparency_enabled(&mut self, enabled: bool) {
        if self.transparency_enabled != enabled {
            self.transparency_enabled = enabled;
            self.mark_pending_dirty(crate::DirtyFlags::CHROME_PAINT);
        }
    }

    #[must_use]
    pub const fn transparency_enabled(&self) -> bool {
        self.transparency_enabled
    }

    pub fn set_surface_style(&mut self, style: unbound_theme::SurfaceStyle) {
        if self.surface_style != style {
            self.surface_style = style;
            self.mark_pending_dirty(crate::DirtyFlags::CHROME_PAINT);
        }
    }

    #[must_use]
    pub const fn surface_style(&self) -> unbound_theme::SurfaceStyle {
        self.surface_style
    }

    pub fn set_corner_settings(&mut self, settings: unbound_theme::CornerSettings) {
        if self.corner_settings != settings {
            self.corner_settings = settings;
            let pref = match settings.window_corner_tier() {
                unbound_theme::WindowCornerTier::DoNotRound => {
                    unbound_platform::WindowCornerPreference::DoNotRound
                }
                unbound_theme::WindowCornerTier::RoundSmall => {
                    unbound_platform::WindowCornerPreference::RoundSmall
                }
                unbound_theme::WindowCornerTier::Round => {
                    unbound_platform::WindowCornerPreference::Round
                }
            };
            self.pending_corner_preference = Some(pref);
        }
    }

    #[must_use]
    pub const fn corner_settings(&self) -> unbound_theme::CornerSettings {
        self.corner_settings
    }

    #[must_use]
    pub const fn corner_context(&self) -> unbound_theme::CornerContext {
        unbound_theme::CornerContext::new(self.corner_settings)
    }

    pub fn set_outline_settings(&mut self, settings: unbound_theme::OutlineSettings) {
        let sanitized = settings.sanitized();
        if self.outline_settings != sanitized {
            self.outline_settings = sanitized;
            self.mark_pending_dirty(crate::DirtyFlags::CHROME_PAINT);
        }
    }

    #[must_use]
    pub const fn outline_settings(&self) -> unbound_theme::OutlineSettings {
        self.outline_settings
    }

    pub fn set_tab_sizing(&mut self, settings: unbound_theme::TabSizingSettings) {
        let sanitized = settings.sanitized();
        if self.tab_sizing != sanitized {
            self.tab_sizing = sanitized;
            self.mark_pending_dirty(crate::DirtyFlags::LAYOUT | crate::DirtyFlags::CHROME_PAINT);
        }
    }

    #[must_use]
    pub const fn tab_sizing(&self) -> unbound_theme::TabSizingSettings {
        self.tab_sizing
    }

    #[must_use]
    pub fn outline_metrics(&self) -> unbound_theme::OutlineMetrics {
        self.outline_settings.metrics()
    }

    pub fn set_single_click_cooldown_ms(&mut self, cooldown_ms: u32) {
        self.single_click_cooldown_ms = cooldown_ms;
        self.pending_single_click_cooldown_ms = Some(cooldown_ms);
    }

    #[must_use]
    pub const fn single_click_cooldown_ms(&self) -> u32 {
        self.single_click_cooldown_ms
    }

    pub fn take_pending_single_click_cooldown_ms(&mut self) -> Option<u32> {
        self.pending_single_click_cooldown_ms.take()
    }

    pub fn set_drag_guard_config(&mut self, config: unbound_workspace::DragGuardConfig) {
        let sanitized = config.sanitized();
        self.drag_guard_config = sanitized;
        self.pending_drag_guard_config = Some(sanitized);
    }

    #[must_use]
    pub const fn drag_guard_config(&self) -> unbound_workspace::DragGuardConfig {
        self.drag_guard_config
    }

    pub fn take_pending_drag_guard_config(&mut self) -> Option<unbound_workspace::DragGuardConfig> {
        self.pending_drag_guard_config.take()
    }

    pub fn set_corner_preference(&mut self, preference: unbound_platform::WindowCornerPreference) {
        self.pending_corner_preference = Some(preference);
    }

    pub fn take_pending_corner_preference(
        &mut self,
    ) -> Option<unbound_platform::WindowCornerPreference> {
        self.pending_corner_preference.take()
    }

    #[must_use]
    pub fn surface_context(&self) -> unbound_widgets::SurfaceContext {
        unbound_widgets::SurfaceContext {
            theme: self.theme,
            style: self.surface_style,
            system_transparency_enabled: self.transparency_enabled,
            corner: self.corner_context(),
            supports_backdrop: true,
            resolved_surfaces: self
                .resolved_theme
                .as_ref()
                .map(|_| self.resolved_surfaces()),
        }
    }

    pub fn set_ui_scale_silent(&mut self, scale: f32) -> f32 {
        let clamped = if scale.is_finite() {
            scale.clamp(
                unbound_theme::zoom::MIN_APP_ZOOM,
                unbound_theme::zoom::MAX_APP_ZOOM,
            )
        } else {
            1.0
        };
        self.ui_scale = clamped;
        self.scale_osd.sync_scale_silent(clamped);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
        self.sync_viewport_from_physical();
        clamped
    }

    pub fn set_ui_scale(&mut self, scale: f32) -> f32 {
        let clamped = if scale.is_finite() {
            scale.clamp(
                unbound_theme::zoom::MIN_APP_ZOOM,
                unbound_theme::zoom::MAX_APP_ZOOM,
            )
        } else {
            1.0
        };
        let changed = (clamped - self.ui_scale).abs() > 1e-4;
        self.ui_scale = clamped;
        if changed {
            self.scale_osd.trigger_show(clamped, self.motion_policy);
        } else {
            self.scale_osd.sync_scale_silent(clamped);
        }
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
        self.sync_viewport_from_physical();
        clamped
    }

    #[must_use]
    pub fn ui_font_family(&self) -> Option<&str> {
        self.ui_font_family.as_deref()
    }

    pub fn set_ui_font_family(&mut self, family: Option<String>) {
        self.ui_font_family = family.and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        });
    }

    #[must_use]
    pub fn cjk_font_family(&self) -> Option<&str> {
        self.cjk_font_family.as_deref()
    }

    pub fn set_cjk_font_family(&mut self, family: Option<String>) {
        self.cjk_font_family = family.and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        });
    }

    #[must_use]
    pub fn effective_cjk_family(&self) -> Option<&str> {
        self.cjk_font_family.as_deref().or(self.cjk_family)
    }

    #[must_use]
    pub fn mono_font_family(&self) -> Option<&str> {
        self.mono_font_family.as_deref()
    }

    pub fn set_mono_font_family(&mut self, family: Option<String>) {
        self.mono_font_family = family.and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        });
    }

    #[must_use]
    pub fn font_scale(&self) -> f32 {
        if self.font_scale.is_finite() {
            self.font_scale.clamp(0.75, 2.0)
        } else {
            1.0
        }
    }

    pub fn set_font_scale(&mut self, scale: f32) -> f32 {
        let clamped = if scale.is_finite() {
            scale.clamp(0.75, 2.0)
        } else {
            1.0
        };
        self.font_scale = clamped;
        clamped
    }

    pub fn step_ui_scale(&mut self, delta_steps: i32) -> f32 {
        let next = unbound_theme::presets::step_ui_scale(self.ui_scale, delta_steps);
        self.ui_scale = next;
        self.scale_osd.trigger_show(next, self.motion_policy);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
        self.sync_viewport_from_physical();
        next
    }

    pub fn set_scale_osd_enabled(&mut self, enabled: bool) {
        self.scale_osd.set_enabled(enabled);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
    }

    #[must_use]
    pub const fn scale_osd_enabled(&self) -> bool {
        self.scale_osd.config.enabled
    }

    pub fn set_scale_osd_config(&mut self, config: ScaleOsdConfig) {
        self.scale_osd.set_config(config);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
    }

    #[must_use]
    pub const fn scale_osd_config(&self) -> ScaleOsdConfig {
        self.scale_osd.config
    }

    pub fn dismiss_scale_osd(&mut self) {
        self.scale_osd.hide_immediately();
        self.scale_osd_remaining = 0.0;
    }

    #[must_use]
    pub fn is_scale_osd_visible(&self) -> bool {
        self.scale_osd.is_visible_on_screen()
    }

    #[must_use]
    pub fn scale_osd_opacity(&self) -> f32 {
        if self.scale_osd.is_visible_on_screen() {
            self.scale_osd.opacity
        } else {
            0.0
        }
    }

    #[must_use]
    pub const fn scale_osd_state(&self) -> &unbound_widgets::ScaleOsdState {
        &self.scale_osd.state
    }

    #[must_use]
    pub fn scale_osd_frame(&self) -> Option<ScaleOsdFrame> {
        let viewport = Rect::new(0.0, 0.0, self.viewport.x, self.viewport.y);
        self.scale_osd.build_frame(
            viewport,
            self.transparency_enabled,
            self.theme == ThemeKind::HighContrast,
        )
    }

    pub(crate) fn tick_scale_osd(&mut self, dt_secs: f32) -> bool {
        let changed = self.scale_osd.tick(dt_secs, self.motion_policy);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
        changed
    }

    pub(crate) fn take_scale_osd_dirty(&mut self) -> bool {
        self.scale_osd.take_dirty()
    }

    pub(crate) fn begin_scale_osd_fade_out(&mut self) {
        self.scale_osd.begin_fade_out(self.motion_policy);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
    }

    pub(crate) fn hit_test_scale_osd(&self, pos: Vec2) -> (bool, Option<ScaleOsdButton>) {
        let viewport = Rect::new(0.0, 0.0, self.viewport.x, self.viewport.y);
        self.scale_osd.hit_test(viewport, pos)
    }

    pub(crate) fn set_scale_osd_pressed(&mut self, btn: Option<ScaleOsdButton>) -> bool {
        let changed = self.scale_osd.pressed_button != btn;
        self.scale_osd.pressed_button = btn;
        changed
    }

    pub(crate) const fn scale_osd_pressed(&self) -> Option<ScaleOsdButton> {
        self.scale_osd.pressed_button
    }

    pub(crate) fn build_scale_osd_desc(&self) -> unbound_widgets::ScaleOsdDesc {
        let viewport = Rect::new(0.0, 0.0, self.viewport.x, self.viewport.y);
        self.scale_osd.build_desc(
            viewport,
            self.transparency_enabled,
            self.theme == ThemeKind::HighContrast,
        )
    }

    pub fn spawn(&self, task: impl FnOnce() -> AppEvent + Send + 'static) {
        let Some(sender) = self.async_sender.clone() else {
            return;
        };
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let event = task();
            if sender.send(event).is_ok() {
                waker.wake();
            }
        });
    }

    pub(crate) fn allocate_timer(&self) -> TimerToken {
        let id = self.timer_tokens.get().saturating_add(1);
        self.timer_tokens.set(id);
        TimerToken::new(id)
    }

    pub(crate) fn take_timer_requests(&mut self) -> (Vec<TimerRequest>, Vec<TimerToken>) {
        (
            core::mem::take(&mut self.timer_requests),
            core::mem::take(&mut self.timer_cancels),
        )
    }

    pub(crate) fn share_timer_tokens(&mut self, tokens: Rc<Cell<u64>>) {
        self.timer_tokens = tokens;
    }

    pub(crate) fn share_state(&mut self, state: Rc<RefCell<WidgetStateStore>>) {
        self.widget_state = state;
    }

    pub(crate) fn install_async(&mut self, sender: Sender<AppEvent>, waker: SharedAppWaker) {
        self.async_sender = Some(sender);
        self.waker = waker;
    }

    #[must_use]
    pub fn action<A: Clone + Send + Sync + 'static>(&self, key: u64) -> Option<A> {
        self.widget_state.borrow().get::<A>(key).cloned()
    }

    #[must_use]
    pub fn action_from_event<A: Clone + Send + Sync + 'static>(
        &self,
        event: &AppEvent,
    ) -> Option<A> {
        event.action::<A>(self)
    }

    pub fn take_action<A: Send + Sync + 'static>(&self, key: u64) -> Option<A> {
        self.widget_state.borrow_mut().remove_state::<A>(key)
    }

    pub fn push_window_command(&mut self, command: WindowCommand) {
        self.pending_window_commands.push(command);
    }

    pub fn request_external_file_drag(
        &mut self,
        request: unbound_platform::OutboundFileDragRequest,
    ) {
        self.pending_window_commands
            .push(WindowCommand::BeginExternalFileDrag(request));
    }

    pub fn request_external_drag(&mut self, request: unbound_platform::OutboundDragRequest) {
        self.pending_window_commands
            .push(WindowCommand::BeginExternalDrag(request));
    }

    pub fn set_throttle_policy(&mut self, policy: unbound_platform::RenderThrottlePolicy) {
        self.pending_window_commands
            .push(WindowCommand::SetThrottlePolicy(policy));
    }

    pub fn open_window(&mut self, config: unbound_platform::WindowConfig) {
        self.pending_window_commands
            .push(WindowCommand::OpenWindow(config));
    }

    pub fn close_window(&mut self, id: unbound_platform::WindowId) {
        self.pending_window_commands
            .push(WindowCommand::CloseWindow(id));
    }

    pub fn exit_app(&mut self) {
        self.pending_window_commands.push(WindowCommand::ExitApp);
    }

    #[must_use]
    pub fn register_custom_cursor(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        hotspot_x: u32,
        hotspot_y: u32,
    ) -> CustomCursorId {
        self.try_register_custom_cursor(rgba, width, height, hotspot_x, hotspot_y)
            .unwrap_or(CustomCursorId(0))
    }

    #[must_use]
    pub fn try_register_custom_cursor(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        hotspot_x: u32,
        hotspot_y: u32,
    ) -> Option<CustomCursorId> {
        unbound_platform::register_custom_cursor(rgba, width, height, hotspot_x, hotspot_y)
    }

    pub fn unregister_custom_cursor(&mut self, id: CustomCursorId) -> bool {
        unbound_platform::unregister_custom_cursor(id)
    }

    pub fn set_ime_cursor_area(&mut self, x: i32, y: i32, width: u32, height: u32) {
        self.pending_window_commands
            .push(WindowCommand::SetImeCursorArea {
                x,
                y,
                width,
                height,
            });
    }

    pub fn set_window_visible(&mut self, visible: bool) {
        self.pending_window_commands
            .push(WindowCommand::SetVisible(visible));
    }

    pub fn hide_window_after_present(&mut self) {
        self.pending_window_commands
            .push(WindowCommand::HideAfterCleanPresent);
    }

    pub fn minimize_window_after_present(&mut self) {
        self.pending_window_commands
            .push(WindowCommand::MinimizeAfterCleanPresent);
    }

    pub fn set_content_shield_policy(
        &mut self,
        policy: unbound_platform::WindowContentShieldPolicy,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetContentShieldPolicy(policy));
    }

    pub fn set_content_shield_active(
        &mut self,
        active: bool,
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetContentShieldActive {
                active,
                iconic_placeholder,
            });
    }

    pub fn set_content_shield_iconic_spec(
        &mut self,
        spec: unbound_platform::IconicPlaceholderSpec,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetContentShieldIconicSpec(spec));
    }

    pub fn activate_window_foreground(&mut self) {
        self.pending_window_commands
            .push(WindowCommand::ActivateForeground);
    }

    pub fn set_window_outer_position(&mut self, x: i32, y: i32) {
        self.pending_window_commands
            .push(WindowCommand::SetOuterPosition { x, y });
    }

    pub fn set_window_bounds(&mut self, x: i32, y: i32, width: u32, height: u32) {
        self.pending_window_commands
            .push(WindowCommand::SetOuterPosition { x, y });
        self.pending_window_commands
            .push(WindowCommand::SetInnerSize { width, height });
    }

    pub fn set_window_outer_rect_current(&mut self, rect: unbound_platform::ScreenRect) {
        self.pending_window_commands
            .push(WindowCommand::SetOuterRect(rect));
    }

    pub fn set_window_min_size(&mut self, min_size: Option<(u32, u32)>) {
        self.pending_window_commands
            .push(WindowCommand::SetMinSize(min_size));
    }

    pub fn set_window_max_size(&mut self, max_size: Option<(u32, u32)>) {
        self.pending_window_commands
            .push(WindowCommand::SetMaxSize(max_size));
    }

    pub fn set_window_maximized(&mut self, maximized: bool) {
        self.pending_window_commands
            .push(WindowCommand::SetMaximized {
                maximized,
                normal_bounds: None,
            });
    }

    pub fn set_window_maximized_with_bounds(
        &mut self,
        maximized: bool,
        normal_bounds: Option<unbound_platform::ScreenRect>,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetMaximized {
                maximized,
                normal_bounds,
            });
    }

    #[must_use]
    pub const fn supports_global_window_positioning(&self) -> bool {
        self.supports_global_window_positioning
    }

    pub fn set_always_on_top(&mut self, topmost: bool) {
        self.pending_window_commands
            .push(WindowCommand::SetAlwaysOnTop(topmost));
    }

    pub fn set_window_region(&mut self, region: Option<WindowRegion>) {
        self.pending_window_commands
            .push(WindowCommand::SetWindowRegion(region));
    }

    pub fn set_backdrop(&mut self, backdrop: Option<WindowBackdropMaterial>) {
        self.window_backdrop = backdrop;
        self.pending_backdrop = Some(backdrop);
    }

    #[must_use]
    pub const fn backdrop(&self) -> Option<WindowBackdropMaterial> {
        self.window_backdrop
    }

    pub fn set_backdrop_strength(&mut self, strength: f32) {
        let sanitized = unbound_backdrop::sanitize_backdrop_strength(strength);
        self.backdrop_strength = sanitized;
        self.pending_backdrop_strength = Some(sanitized);
    }

    #[must_use]
    pub const fn backdrop_strength(&self) -> f32 {
        self.backdrop_strength
    }

    #[must_use]
    pub const fn is_always_on_top(&self) -> bool {
        self.window_always_on_top
    }

    #[must_use]
    pub const fn is_fullscreen(&self) -> bool {
        self.window_fullscreen
    }

    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.pending_window_commands
            .push(WindowCommand::SetFullscreen(fullscreen));
    }

    pub fn set_window_fullscreen(&mut self, id: unbound_platform::WindowId, fullscreen: bool) {
        self.pending_window_commands
            .push(WindowCommand::SetWindowFullscreen { id, fullscreen });
    }

    pub fn set_taskbar_progress(
        &mut self,
        completed: u64,
        total: u64,
        state: unbound_platform::TaskbarProgressState,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetTaskbarProgress {
                completed,
                total,
                state,
            });
    }

    pub(crate) fn share_tray_host(&mut self, host: Rc<RefCell<ManagedTrayHost>>) {
        self.tray_host = host;
    }

    pub fn mount_tray(
        &mut self,
        config: unbound_platform::TrayConfig,
    ) -> Result<unbound_platform::TrayId, String> {
        self.tray_host.borrow_mut().mount(config)
    }

    pub fn unmount_tray(&mut self, id: unbound_platform::TrayId) -> bool {
        self.tray_host.borrow_mut().unmount(id)
    }

    pub fn tray_set_tooltip(
        &self,
        id: unbound_platform::TrayId,
        tooltip: impl Into<String>,
    ) -> bool {
        self.tray_host.borrow().set_tooltip(id, tooltip)
    }

    pub fn tray_set_icon(
        &self,
        id: unbound_platform::TrayId,
        icon: unbound_platform::TrayIconSource,
    ) -> bool {
        self.tray_host.borrow().set_icon(id, icon)
    }

    pub fn tray_set_status(
        &self,
        id: unbound_platform::TrayId,
        status: unbound_platform::TrayStatus,
    ) -> bool {
        self.tray_host.borrow().set_status(id, status)
    }

    pub fn tray_set_visible(&self, id: unbound_platform::TrayId, visible: bool) -> bool {
        self.tray_host.borrow().set_visible(id, visible)
    }

    pub fn tray_set_menu(
        &self,
        id: unbound_platform::TrayId,
        menu: unbound_platform::TrayMenuModel,
    ) -> Option<unbound_platform::TrayMenuDiff> {
        self.tray_host.borrow().set_menu(id, menu)
    }

    pub fn tray_set_rescue_menu(
        &self,
        id: unbound_platform::TrayId,
        menu: unbound_platform::TrayMenuModel,
    ) -> Option<unbound_platform::TrayMenuDiff> {
        self.tray_host.borrow().set_rescue_menu(id, menu)
    }

    pub fn tray_set_activation_policy(
        &self,
        id: unbound_platform::TrayId,
        policy: unbound_platform::TrayActivationPolicy,
    ) -> bool {
        self.tray_host.borrow().set_activation_policy(id, policy)
    }

    pub fn tray_set_theme(
        &self,
        id: unbound_platform::TrayId,
        theme: unbound_platform::TrayThemeMode,
    ) -> bool {
        self.tray_host.borrow().set_theme(id, theme)
    }

    pub fn tray_register_rescue_callback(
        &self,
        id: unbound_platform::TrayId,
        menu_id: unbound_platform::TrayMenuId,
        callback: impl Fn() + Send + Sync + 'static,
    ) -> bool {
        self.tray_host
            .borrow()
            .register_rescue_callback(id, menu_id, callback)
    }

    pub fn tray_unregister_rescue_callback(
        &self,
        id: unbound_platform::TrayId,
        menu_id: unbound_platform::TrayMenuId,
    ) -> bool {
        self.tray_host
            .borrow()
            .unregister_rescue_callback(id, menu_id)
    }

    pub fn tray_show_notification(
        &self,
        id: unbound_platform::TrayId,
        title: &str,
        body: &str,
        severity: unbound_platform::TrayNotificationSeverity,
    ) -> bool {
        self.tray_host
            .borrow()
            .show_notification(id, title, body, severity)
    }

    pub fn tray_set_heartbeat_timeout_ms(
        &self,
        id: unbound_platform::TrayId,
        timeout_ms: u64,
    ) -> bool {
        self.tray_host
            .borrow()
            .set_heartbeat_timeout_ms(id, timeout_ms)
    }

    pub fn tray_set_heartbeat_stalled_override(
        &self,
        id: unbound_platform::TrayId,
        stalled: Option<bool>,
    ) -> bool {
        self.tray_host
            .borrow()
            .set_heartbeat_stalled_override(id, stalled)
    }

    #[must_use]
    pub fn tray_is_heartbeat_stalled(&self, id: unbound_platform::TrayId) -> bool {
        self.tray_host.borrow().is_heartbeat_stalled(id)
    }

    #[must_use]
    pub fn has_live_tray(&self) -> bool {
        self.tray_host.borrow().has_live_tray()
    }

    #[must_use]
    pub fn tray_active_count(&self) -> usize {
        self.tray_host.borrow().active_count()
    }

    pub fn set_menu_presentation_policy(
        &self,
        id: unbound_platform::TrayId,
        policy: TrayMenuPresentationPolicy,
    ) -> bool {
        self.tray_host
            .borrow()
            .set_menu_presentation_policy(id, policy)
    }

    pub fn set_custom_menu_timeout_ms(
        &self,
        id: unbound_platform::TrayId,
        timeout_ms: u64,
    ) -> bool {
        self.tray_host
            .borrow()
            .set_custom_menu_timeout_ms(id, timeout_ms)
    }

    #[must_use]
    pub fn supports_custom_menu(&self) -> bool {
        self.tray_host.borrow().supports_custom_menu()
    }

    #[must_use]
    pub fn drain_custom_menu_requests(&self) -> Vec<TrayCustomMenuRequest> {
        self.tray_host.borrow().drain_custom_menu_requests()
    }

    pub fn claim_custom_menu(
        &self,
        id: unbound_platform::TrayId,
        request_id: TrayMenuRequestId,
    ) -> bool {
        self.tray_host.borrow().claim_custom_menu(id, request_id)
    }

    pub fn reject_custom_menu(
        &self,
        id: unbound_platform::TrayId,
        request_id: TrayMenuRequestId,
    ) -> bool {
        self.tray_host.borrow().reject_custom_menu(id, request_id)
    }

    pub fn dispatch_custom_menu_command(
        &self,
        id: unbound_platform::TrayId,
        menu_id: unbound_platform::TrayMenuId,
    ) -> bool {
        self.tray_host
            .borrow()
            .dispatch_custom_menu_command(id, menu_id)
    }

    #[must_use]
    pub fn last_presentation_outcome(&self) -> Option<TrayMenuPresentationOutcome> {
        self.tray_host.borrow().last_presentation_outcome()
    }

    pub fn record_presentation_outcome(&self, outcome: TrayMenuPresentationOutcome) {
        self.tray_host.borrow().record_presentation_outcome(outcome);
    }

    pub fn set_window_close_policy(&mut self, policy: WindowClosePolicy) {
        self.window_close_policy = policy;
    }

    #[must_use]
    pub const fn window_close_policy(&self) -> WindowClosePolicy {
        self.window_close_policy
    }

    #[must_use]
    pub const fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    pub fn request_capture(&mut self, node: u64) {
        self.request_capture = Some(CaptureRequest::Grab(node));
    }

    pub fn release_capture(&mut self) {
        self.request_capture = Some(CaptureRequest::Release);
    }

    #[must_use]
    pub const fn active_drag_kind(&self) -> ActiveDragKind {
        self.active_drag_kind
    }

    #[must_use]
    pub const fn global_drag_state(&self) -> &GlobalDragState {
        &self.global_drag_state
    }

    #[must_use]
    pub const fn last_drag_consumed_by_widget(&self) -> bool {
        self.last_drag_consumed_by_widget
    }

    pub fn begin_data_drag(&mut self, summary: DragPayloadSummary) -> Result<(), DragConflict> {
        let requested = ActiveDragKind::DataDrag {
            source_window: Some(unbound_workspace::WindowId::new(0)),
            is_external: false,
        };
        if self.active_drag_kind.is_active() {
            return Err(DragConflict {
                active: self.active_drag_kind,
                requested,
            });
        }
        let cursor = self.pointer;
        self.active_drag_kind = requested;
        self.global_drag_state.kind = requested;
        self.global_drag_state.generation = self.global_drag_state.generation.saturating_add(1);
        self.global_drag_state.payload = Some(summary.clone());
        self.global_drag_state.cursor = Some([cursor.x, cursor.y]);
        self.global_drag_state.effect = DropEffect::Copy;
        self.global_drag_state.guard_phase = DragGuardPhase::Arming;
        self.global_drag_state.hovered_target = None;
        self.data_drag_requests.push(DataDragRequest::Begin {
            summary,
            cursor: Some(cursor),
            effect: DropEffect::Copy,
        });
        Ok(())
    }

    pub fn end_data_drag(&mut self) -> bool {
        if !self.global_drag_state.is_in_app_data_drag() {
            return false;
        }
        self.active_drag_kind = ActiveDragKind::None;
        self.global_drag_state.kind = ActiveDragKind::None;
        self.global_drag_state.generation = self.global_drag_state.generation.saturating_add(1);
        self.global_drag_state.payload = None;
        self.global_drag_state.cursor = None;
        self.global_drag_state.effect = DropEffect::None;
        self.global_drag_state.guard_phase = DragGuardPhase::Idle;
        self.global_drag_state.hovered_target = None;
        self.data_drag_requests.push(DataDragRequest::End);
        true
    }

    pub fn cancel_data_drag(&mut self) -> bool {
        if !self.active_drag_kind.is_data_drag() {
            return false;
        }
        self.active_drag_kind = ActiveDragKind::None;
        self.global_drag_state.kind = ActiveDragKind::None;
        self.global_drag_state.generation = self.global_drag_state.generation.saturating_add(1);
        self.global_drag_state.payload = None;
        self.global_drag_state.cursor = None;
        self.global_drag_state.effect = DropEffect::None;
        self.global_drag_state.guard_phase = DragGuardPhase::Idle;
        self.global_drag_state.hovered_target = None;
        self.clear_edge_autoscroll();
        self.data_drag_requests.push(DataDragRequest::Cancel);
        true
    }

    pub fn begin_marquee_select(&mut self, region_id: u64) -> Result<(), DragConflict> {
        let requested = ActiveDragKind::MarqueeSelect {
            window_id: unbound_workspace::WindowId::new(0),
            region_id,
        };
        if self.active_drag_kind.is_active() {
            return Err(DragConflict {
                active: self.active_drag_kind,
                requested,
            });
        }
        self.active_drag_kind = requested;
        self.marquee_drag_request = Some(MarqueeDragRequest::Begin(region_id));
        Ok(())
    }

    pub fn finish_marquee_select(&mut self, region_id: u64) -> bool {
        if matches!(
            self.active_drag_kind,
            ActiveDragKind::MarqueeSelect {
                region_id: active_id,
                ..
            } if active_id == region_id
        ) {
            self.active_drag_kind = ActiveDragKind::None;
            self.marquee_drag_request = Some(MarqueeDragRequest::Finish(region_id));
            true
        } else {
            false
        }
    }

    pub fn cancel_marquee_select(&mut self) -> bool {
        if self.active_drag_kind.is_marquee_select() {
            self.active_drag_kind = ActiveDragKind::None;
            self.marquee_drag_request = Some(MarqueeDragRequest::Cancel);
            self.clear_edge_autoscroll();
            true
        } else {
            false
        }
    }

    pub fn begin_item_reorder(&mut self, list_id: u64, item_id: u64) -> Result<(), DragConflict> {
        let requested = ActiveDragKind::ItemReorder {
            window_id: unbound_workspace::WindowId::new(0),
            list_id,
            item_id,
        };
        if self.active_drag_kind.is_active() {
            return Err(DragConflict {
                active: self.active_drag_kind,
                requested,
            });
        }
        self.active_drag_kind = requested;
        self.item_reorder_drag_request = Some(ItemReorderDragRequest::Begin { list_id, item_id });
        Ok(())
    }

    pub fn finish_item_reorder(&mut self, list_id: u64, item_id: u64) -> bool {
        if matches!(
            self.active_drag_kind,
            ActiveDragKind::ItemReorder {
                list_id: active_list,
                item_id: active_item,
                ..
            } if active_list == list_id && active_item == item_id
        ) {
            self.active_drag_kind = ActiveDragKind::None;
            self.item_reorder_drag_request =
                Some(ItemReorderDragRequest::Finish { list_id, item_id });
            true
        } else {
            false
        }
    }

    pub fn cancel_item_reorder(&mut self) -> bool {
        if self.active_drag_kind.is_item_reorder() {
            self.active_drag_kind = ActiveDragKind::None;
            self.item_reorder_drag_request = Some(ItemReorderDragRequest::Cancel);
            self.clear_edge_autoscroll();
            true
        } else {
            false
        }
    }

    pub fn request_bring_into_view(&mut self, target: u64) {
        self.request_bring_into_view = Some(target);
    }

    pub fn cancel_drag(&mut self) {
        self.pressed = None;
        self.request_cancel_drag = true;
    }

    pub fn open_floating_window(
        &mut self,
        config: unbound_platform::WindowConfig,
        placement: Option<unbound_platform::FloatingPlacementStrategy>,
    ) {
        self.pending_window_commands
            .push(WindowCommand::OpenFloatingWindow { config, placement });
    }

    pub fn open_floating_window_with_tag(
        &mut self,
        config: unbound_platform::WindowConfig,
        placement: Option<unbound_platform::FloatingPlacementStrategy>,
        tag: u64,
    ) {
        self.pending_window_commands
            .push(WindowCommand::OpenFloatingWindowWithTag {
                config,
                placement,
                tag,
            });
    }

    pub fn set_window_visible_no_activate(
        &mut self,
        id: unbound_platform::WindowId,
        visible: bool,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetWindowVisibleNoActivate { id, visible });
    }

    pub fn set_window_always_on_top(&mut self, id: unbound_platform::WindowId, topmost: bool) {
        self.pending_window_commands
            .push(WindowCommand::SetWindowAlwaysOnTop { id, topmost });
    }

    pub fn set_window_click_through(
        &mut self,
        id: unbound_platform::WindowId,
        click_through: bool,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetWindowClickThrough { id, click_through });
    }

    pub fn set_window_outer_rect(
        &mut self,
        id: unbound_platform::WindowId,
        rect: unbound_platform::ScreenRect,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetWindowOuterRect { id, rect });
    }

    pub fn snap_floating_window(
        &mut self,
        id: unbound_platform::WindowId,
        desired: unbound_platform::ScreenRect,
        snap_threshold: i32,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SnapFloatingWindow {
                id,
                desired,
                snap_threshold,
            });
    }

    pub fn close_floating_window(&mut self, id: unbound_platform::WindowId) {
        self.pending_window_commands
            .push(WindowCommand::CloseFloatingWindow(id));
    }

    #[must_use]
    pub const fn window_id(&self) -> unbound_platform::WindowId {
        self.window_id
    }

    #[must_use]
    pub const fn is_window_occluded(&self) -> bool {
        self.window_occluded
    }

    #[must_use]
    pub const fn outer_position(&self) -> (i32, i32) {
        (self.window_outer_bounds.x, self.window_outer_bounds.y)
    }

    #[must_use]
    pub const fn outer_bounds(&self) -> unbound_platform::ScreenRect {
        self.window_outer_bounds
    }

    #[must_use]
    pub const fn normal_bounds(&self) -> Option<unbound_platform::ScreenRect> {
        self.window_normal_bounds
    }

    #[must_use]
    pub const fn ime_preedit_active(&self) -> bool {
        self.ime_preedit_active
    }

    #[must_use]
    pub const fn is_text_input_active(&self) -> bool {
        self.ime_preedit_active
            || self.text_input_key_context
            || self.focused_text_input_mode.is_active()
    }

    #[must_use]
    pub const fn is_ime_allowed(&self) -> bool {
        if !self.window_focused {
            return false;
        }
        match self.focused_text_input_mode {
            TextInputMode::Active { ime_allowed, .. } => ime_allowed,
            TextInputMode::None => self.text_input_key_context,
        }
    }

    #[must_use]
    pub const fn is_ime_composing(&self) -> bool {
        self.ime_preedit_active
    }

    #[must_use]
    pub const fn text_input_mode(&self) -> TextInputMode {
        self.focused_text_input_mode
    }

    #[must_use]
    pub fn all_window_geometries(&self) -> &[WindowGeometry] {
        &self.all_window_geometries
    }

    pub fn set_dock_drop_enabled(&mut self, enabled: bool) {
        self.dock_drop_enabled = enabled;
    }

    #[must_use]
    pub const fn dock_drop_enabled(&self) -> bool {
        self.dock_drop_enabled
    }

    #[must_use]
    pub fn monitor_work_areas(&self) -> &[unbound_platform::MonitorWorkArea] {
        &self.monitor_work_areas
    }

    #[must_use]
    pub fn window_at_screen_pos(
        &self,
        screen_x: i32,
        screen_y: i32,
    ) -> Option<unbound_platform::WindowId> {
        if !self.all_window_geometries.is_empty() {
            return self
                .all_window_geometries
                .iter()
                .find(|geom| {
                    geom.visible
                        && !geom.click_through
                        && geom.contains_screen_pos(screen_x, screen_y)
                })
                .map(|geom| geom.id);
        }
        let b = self.window_outer_bounds;
        let in_x = i64::from(screen_x) >= i64::from(b.x)
            && i64::from(screen_x) < i64::from(b.x) + i64::from(b.width);
        let in_y = i64::from(screen_y) >= i64::from(b.y)
            && i64::from(screen_y) < i64::from(b.y) + i64::from(b.height);
        if in_x && in_y && !b.is_empty() {
            Some(self.window_id)
        } else {
            None
        }
    }

    pub fn sync_drag_proxy_ghost(
        &mut self,
        title: impl Into<String>,
        screen_rect: unbound_platform::ScreenRect,
        visible: bool,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SyncDragProxyGhost {
                title: title.into(),
                screen_rect,
                visible,
            });
    }

    pub fn sync_drag_proxy_composite(
        &mut self,
        title: impl Into<String>,
        screen_rect: unbound_platform::ScreenRect,
        visible: bool,
        content: DragProxyContent,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SyncDragProxyComposite {
                title: title.into(),
                screen_rect,
                visible,
                content,
            });
    }

    pub fn sync_drag_proxy_hud(
        &mut self,
        screen_rect: unbound_platform::ScreenRect,
        visible: bool,
        hud_spec: unbound_widgets::DragFeedbackHudSpec,
    ) {
        let title = unbound_widgets::build_drag_hud_layout(&hud_spec).primary_label;
        self.sync_drag_proxy_composite(
            title,
            screen_rect,
            visible,
            DragProxyContent::hud_only(hud_spec),
        );
    }

    pub fn close_drag_proxy_ghost(&mut self) {
        self.pending_window_commands
            .push(WindowCommand::CloseDragProxyGhost);
    }

    pub fn set_target_window_outer_position(
        &mut self,
        target: unbound_platform::WindowId,
        x: i32,
        y: i32,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetTargetOuterPosition { target, x, y });
    }

    pub fn set_target_window_visible(&mut self, target: unbound_platform::WindowId, visible: bool) {
        self.pending_window_commands
            .push(WindowCommand::SetTargetVisible { target, visible });
    }

    pub fn set_target_content_shield_policy(
        &mut self,
        target: unbound_platform::WindowId,
        policy: unbound_platform::WindowContentShieldPolicy,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetTargetContentShieldPolicy { target, policy });
    }

    pub fn set_target_content_shield_active(
        &mut self,
        target: unbound_platform::WindowId,
        active: bool,
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetTargetContentShieldActive {
                target,
                active,
                iconic_placeholder,
            });
    }

    pub fn set_target_window_visual_stealth(
        &mut self,
        target: unbound_platform::WindowId,
        stealth: bool,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetTargetVisualStealth { target, stealth });
    }

    pub fn set_target_window_visual_opacity(
        &mut self,
        target: unbound_platform::WindowId,
        opacity: f32,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetTargetVisualOpacity { target, opacity });
    }

    pub fn set_target_window_click_through(
        &mut self,
        target: unbound_platform::WindowId,
        click_through: bool,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetTargetClickThrough {
                target,
                click_through,
            });
    }

    pub fn activate_target_window(&mut self, target: unbound_platform::WindowId) {
        self.pending_window_commands
            .push(WindowCommand::ActivateTargetWindow { target });
    }

    #[must_use]
    pub fn viewport_slot(&self, id: unbound_gpu::ViewportId) -> Option<u32> {
        self.custom_viewport_slots.get(&id).copied()
    }

    pub fn stop_pointer_propagation(&mut self) {
        self.pointer_propagation_stopped = true;
    }

    pub fn set_viewport_render_scale(&mut self, id: unbound_gpu::ViewportId, render_scale: f32) {
        self.pending_viewport_render_scales.push((id, render_scale));
    }

    pub fn register_viewport_pass_factory(
        &mut self,
        id: unbound_gpu::ViewportId,
        factory: impl Fn() -> Box<dyn unbound_gpu::CustomViewportPass> + Send + Sync + 'static,
    ) {
        self.pending_viewport_pass_ops
            .push(ViewportPassOp::RegisterFactory {
                id,
                factory: std::sync::Arc::new(factory),
            });
    }

    pub fn unregister_viewport_pass(&mut self, id: unbound_gpu::ViewportId) {
        self.pending_viewport_pass_ops
            .push(ViewportPassOp::Unregister { id });
    }
}

pub(crate) fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::performance::PerformanceCollector;
    use unbound_widgets::PerfSeverity;

    #[test]
    fn app_context_custom_metric_ops_preserve_group_severity_and_order() {
        let mut ctx = AppContext::new(Vec2::new(1280.0, 720.0));
        let snap_ref_a = core::ptr::from_ref(ctx.performance_snapshot());
        let snap_ref_b = core::ptr::from_ref(ctx.performance_snapshot());
        assert!(core::ptr::eq(snap_ref_a, snap_ref_b));

        ctx.set_custom_perf_metric("Legacy", "10", Some("compat".to_owned()));
        ctx.upsert_custom_metric(
            CustomMetric::new("Batch", "64")
                .with_group("IO")
                .with_severity(PerfSeverity::Info)
                .with_detail("ring"),
        );
        ctx.set_custom_metrics_group(
            "Scheduler",
            vec![
                CustomMetric::new("Tasks", "12").with_severity(PerfSeverity::Good),
                CustomMetric::new("Stalls", "2").with_severity(PerfSeverity::Caution),
            ],
        );
        ctx.remove_custom_metric("Stalls");

        let mut collector = PerformanceCollector::new();
        for op in ctx.pending_custom_metrics.drain(..) {
            collector.apply_pending_custom_metric_op(op);
        }

        let metrics = &collector.snapshot().custom_metrics;
        assert_eq!(metrics.len(), 3);
        assert_eq!(metrics[0].label, "Legacy");
        assert_eq!(metrics[0].detail.as_deref(), Some("compat"));
        assert_eq!(metrics[1].label, "Batch");
        assert_eq!(metrics[1].group.as_deref(), Some("IO"));
        assert_eq!(metrics[1].severity, Some(PerfSeverity::Info));
        assert_eq!(metrics[2].label, "Tasks");
        assert_eq!(metrics[2].group.as_deref(), Some("Scheduler"));
        assert_eq!(metrics[2].severity, Some(PerfSeverity::Good));

        ctx.clear_custom_metric_group("Scheduler");
        for op in ctx.pending_custom_metrics.drain(..) {
            collector.apply_pending_custom_metric_op(op);
        }
        assert_eq!(collector.snapshot().custom_metrics.len(), 2);

        ctx.clear_custom_perf_metrics();
        for op in ctx.pending_custom_metrics.drain(..) {
            collector.apply_pending_custom_metric_op(op);
        }
        assert!(collector.snapshot().custom_metrics.is_empty());
    }
}
