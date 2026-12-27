use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};

use unbound_anim::{Spring, SpringPreset};
use unbound_app::{AssetHub, I18nBundle, Locale, TrayMenuPresentationOutcome, set_global_locale};
use unbound_asset::{AssetId, StagingRing};
use unbound_backdrop::{
    BackdropCapabilities, BackdropCombination, BackdropPlan, BackdropSelection, BackdropSource,
    DEFAULT_ACRYLIC_TINT_ARGB, DEFAULT_BACKDROP_STRENGTH, MaterialKind, is_illegal_combination,
    native_available, resolve_combination, sanitize_backdrop_strength, selectable,
};
use unbound_canvas::{TransactionKind, UndoStack};
use unbound_icons::FluentIcon;
use unbound_math::{Rect, Vec2};
use unbound_platform::{
    DEFAULT_CUSTOM_MENU_TIMEOUT_MS, TrayId, TrayMenuPresentationPolicy, TrayStatus,
};
use unbound_ui::settings::{SettingsController, WriteUrgency};
use unbound_widgets::curve_editor::CurveEditorState;
use unbound_widgets::progress::ProgressState;
use unbound_widgets::text_input::TextEditState;
use unbound_widgets::{
    CalendarSelectionMode, CalendarState, ControlCategory, ControlClass, ControlOrigin,
    ControlRoadmap, DatePickerDesc, NaiveDate, SearchBoxState, SearchItem, WidgetCatalogId,
};
use unbound_workspace::{
    ContentId, TabGroupColor, WindowId, Workspace, WorkspacePolicy, WorkspaceSpaceIcon,
    WorkspaceSpaceManager,
};
use unbound_world::virtualize::{VirtualList, WindowUpdate};

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::custom_viewport_pass::{
    SHOWCASE_CUSTOM_VIEWPORT_ID, ShowcaseViewportPalette, ShowcaseViewportPassState,
};
use crate::pages::components::canvas_graph_and_devtools::{
    CUSTOM_VP_KNOB_ANIMATE, CUSTOM_VP_KNOB_BORDER_WIDTH, CUSTOM_VP_KNOB_DISABLED,
    CUSTOM_VP_KNOB_INTERACTIVE, CUSTOM_VP_KNOB_MSAA, CUSTOM_VP_KNOB_OPACITY,
    CUSTOM_VP_KNOB_PALETTE, CUSTOM_VP_KNOB_RENDER_SCALE, CUSTOM_VP_KNOB_TRANSPARENT_BG,
};
use crate::pages::parity_report::ParityInspectorState;
use crate::pages::{ExampleDef, KnobSpec, PageId, PageTemplate};
use crate::standalone_demo::StandaloneDemoKind;

pub use unbound_theme::ThemeKind;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrayIconMode {
    #[default]
    CustomRgba,
    ThemeName,
    AppDefault,
}

impl TrayIconMode {
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::CustomRgba => Self::ThemeName,
            Self::ThemeName => Self::AppDefault,
            Self::AppDefault => Self::CustomRgba,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::CustomRgba => "Custom RGBA",
            Self::ThemeName => "Theme Name",
            Self::AppDefault => "App Default",
        }
    }
}

pub const TRAY_EVENT_LOG_CAP: usize = 6;

#[derive(Clone, Debug)]
pub struct TrayDemoState {
    pub tray_id: Option<TrayId>,
    pub mounted: bool,
    pub visible: bool,
    pub status: TrayStatus,
    pub icon_mode: TrayIconMode,
    pub tooltip_preset: usize,
    pub tooltip: String,
    pub close_to_tray: bool,
    pub window_hidden_to_tray: bool,
    pub menu_checked_option: bool,
    pub extra_menu_item: bool,
    pub menu_revision: u32,
    pub heartbeat_stalled: bool,
    pub notification_count: u32,
    pub rescue_trigger_count: u32,
    pub backend_name: String,
    pub event_log: VecDeque<String>,
    pub pending_notification: bool,
    pub pending_hide_window: bool,
    pub menu_presentation_policy: TrayMenuPresentationPolicy,
    pub custom_menu_timeout_ms: u64,
    pub last_presentation_outcome: Option<TrayMenuPresentationOutcome>,
    pub supports_custom_menu: bool,
}

impl Default for TrayDemoState {
    fn default() -> Self {
        Self {
            tray_id: None,
            mounted: true,
            visible: true,
            status: TrayStatus::Active,
            icon_mode: TrayIconMode::CustomRgba,
            tooltip_preset: 0,
            tooltip: crate::tray::TOOLTIP_PRESETS[0].to_owned(),
            close_to_tray: false,
            window_hidden_to_tray: false,
            menu_checked_option: true,
            extra_menu_item: false,
            menu_revision: 0,
            heartbeat_stalled: false,
            notification_count: 0,
            rescue_trigger_count: 0,
            backend_name: "pending".to_owned(),
            event_log: VecDeque::new(),
            pending_notification: false,
            pending_hide_window: false,
            menu_presentation_policy: TrayMenuPresentationPolicy::CustomWithNativeFallback,
            custom_menu_timeout_ms: DEFAULT_CUSTOM_MENU_TIMEOUT_MS,
            last_presentation_outcome: None,
            supports_custom_menu: false,
        }
    }
}

impl TrayDemoState {
    pub fn push_log(&mut self, entry: impl Into<String>) {
        self.event_log.push_front(entry.into());
        while self.event_log.len() > TRAY_EVENT_LOG_CAP {
            let _ = self.event_log.pop_back();
        }
    }

    pub fn cycle_tooltip(&mut self) {
        self.tooltip_preset = (self.tooltip_preset + 1) % crate::tray::TOOLTIP_PRESETS.len();
        self.tooltip = crate::tray::TOOLTIP_PRESETS[self.tooltip_preset].to_owned();
    }

    pub fn cycle_status(&mut self) {
        self.status = match self.status {
            TrayStatus::Active => TrayStatus::Passive,
            TrayStatus::Passive => TrayStatus::NeedsAttention,
            TrayStatus::NeedsAttention => TrayStatus::Active,
        };
    }

    pub fn cycle_icon_mode(&mut self) {
        self.icon_mode = self.icon_mode.next();
    }

    #[must_use]
    pub const fn status_label(&self) -> &'static str {
        match self.status {
            TrayStatus::Active => "Active",
            TrayStatus::Passive => "Passive",
            TrayStatus::NeedsAttention => "NeedsAttention",
        }
    }

    pub fn toggle_menu_presentation_policy(&mut self) {
        self.menu_presentation_policy = match self.menu_presentation_policy {
            TrayMenuPresentationPolicy::CustomWithNativeFallback => {
                TrayMenuPresentationPolicy::NativeOnly
            }
            TrayMenuPresentationPolicy::NativeOnly => {
                TrayMenuPresentationPolicy::CustomWithNativeFallback
            }
        };
    }

    #[must_use]
    pub const fn menu_presentation_policy_label(&self) -> &'static str {
        match self.menu_presentation_policy {
            TrayMenuPresentationPolicy::CustomWithNativeFallback => "Custom + Fallback",
            TrayMenuPresentationPolicy::NativeOnly => "Native Only",
        }
    }

    #[must_use]
    pub const fn last_presentation_outcome_label(&self) -> &'static str {
        match self.last_presentation_outcome {
            Some(TrayMenuPresentationOutcome::Custom) => "Custom",
            Some(TrayMenuPresentationOutcome::NativeFallback) => "NativeFallback",
            Some(TrayMenuPresentationOutcome::NativeRescue) => "NativeRescue",
            None => "None",
        }
    }
}

pub const ZOOM_STEPS: [f32; 4] = [1.0, 1.25, 1.5, 2.0];

pub const FRAME_HISTORY_CAP: usize = 96;

#[derive(Clone, Copy, Debug, Default)]
pub struct FrameSample {
    pub ms: f32,
    pub upload: f32,
    pub draws: f32,
}

#[derive(Clone, Debug, Default)]
pub struct TextEditor {
    pub edit: TextEditState,
    pub focused: bool,
    pub blink: f32,
}

impl TextEditor {
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            edit: TextEditState::with_text(text),
            focused: false,
            blink: 0.0,
        }
    }

    #[must_use]
    pub fn text(&self) -> &str {
        self.edit.text()
    }

    pub fn focus(&mut self) {
        self.focused = true;
        self.blink = 0.0;
    }

    pub fn blur(&mut self) {
        self.focused = false;
        self.blink = 0.0;
        self.edit.cancel_composition();
        self.edit.set_cursor(self.edit.cursor(), false);
    }

    pub fn touch(&mut self) {
        self.blink = 0.0;
    }

    pub fn tick(&mut self, dt: f32) {
        if self.focused {
            self.blink = (self.blink + dt).rem_euclid(1.06);
        }
    }

    #[must_use]
    pub fn caret_visible(&self) -> bool {
        self.focused && self.blink < 0.53
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShowcaseSearchBox {
    pub inner: SearchBoxState,
    pub blink: f32,
}

impl ShowcaseSearchBox {
    #[must_use]
    pub fn with_text(text: impl Into<String>) -> Self {
        let mut inner = SearchBoxState::new();
        inner.edit.set_text(text);
        Self { inner, blink: 0.0 }
    }

    #[must_use]
    pub fn text(&self) -> &str {
        self.inner.edit.text()
    }

    pub fn focus(&mut self) {
        self.inner.focused = true;
        self.blink = 0.0;
    }

    pub fn blur(&mut self) {
        self.inner.focused = false;
        self.inner.open = false;
        self.inner.search_bar_expanded = false;
        self.blink = 0.0;
        self.inner.edit.cancel_composition();
        self.inner.edit.set_cursor(self.inner.edit.cursor(), false);
    }

    pub fn clear_query(&mut self) {
        self.inner.edit.set_text(String::new());
        self.inner.open = false;
        self.inner.highlighted_index = None;
        self.inner.scroll_offset_y = 0.0;
        self.inner.cache.invalidate();
    }

    pub fn touch(&mut self) {
        self.blink = 0.0;
    }

    pub fn tick(&mut self, dt: f32) {
        if self.inner.focused {
            self.blink = (self.blink + dt).rem_euclid(1.06);
        }
    }

    #[must_use]
    pub fn caret_visible(&self) -> bool {
        self.inner.focused && self.blink < 0.53
    }
}

impl core::ops::Deref for ShowcaseSearchBox {
    type Target = SearchBoxState;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl core::ops::DerefMut for ShowcaseSearchBox {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum EditorId {
    Search,
    Demo,
    Fps,
}

impl EditorId {
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Search => 0,
            Self::Demo => 1,
            Self::Fps => 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceSpaceTab {
    pub id: u64,
    pub title: String,
    pub group_color: TabGroupColor,
}

#[derive(Clone, Debug)]
pub struct PanelStackDemoState {
    pub stack: unbound_widgets::panel_stack::PanelStackState,
    pub items: Vec<unbound_widgets::panel_stack::PanelStackItem>,
    pub variant: unbound_widgets::panel_stack::PanelStackVariant,
    pub density: unbound_widgets::panel_stack::PanelStackDensity,
    pub layers: Vec<String>,
    pub assets: Vec<String>,
    pub last_action: String,
    pub panel_rects: std::cell::RefCell<Vec<(String, Rect)>>,
}

impl Default for PanelStackDemoState {
    fn default() -> Self {
        use unbound_icons::FluentIcon;
        use unbound_widgets::panel_stack::{
            PanelSizing, PanelStackDensity, PanelStackItem, PanelStackState, PanelStackVariant,
        };
        use unbound_widgets::shell::WidgetIcon;

        let items = vec![
            PanelStackItem::new("properties", "Properties")
                .with_icon(WidgetIcon::fluent(FluentIcon::Settings))
                .with_sizing(PanelSizing::intrinsic_clamped(Some(68.0), Some(110.0)))
                .with_default_expanded(true),
            PanelStackItem::new("layers", "Scene Layers")
                .with_icon(WidgetIcon::fluent(FluentIcon::Layers))
                .with_sizing(PanelSizing::flex_weighted(1.0, 92.0))
                .with_default_expanded(true),
            PanelStackItem::new("assets", "Asset Library")
                .with_icon(WidgetIcon::fluent(FluentIcon::Folder))
                .with_sizing(PanelSizing::flex_weighted(0.85, 84.0))
                .with_default_expanded(true),
            PanelStackItem::new("pinned", "Pinned Summary")
                .with_icon(WidgetIcon::fluent(FluentIcon::Pin))
                .with_sizing(PanelSizing::intrinsic_clamped(Some(42.0), Some(56.0)))
                .with_collapsible(false)
                .with_default_expanded(true),
        ];
        let mut stack = PanelStackState::new();
        let _ = stack.sync_items(&items);
        Self {
            stack,
            items,
            variant: PanelStackVariant::Sidebar,
            density: PanelStackDensity::Balanced,
            layers: vec![
                "Main Viewport".to_owned(),
                "HUD Overlay".to_owned(),
                "Snap Guides".to_owned(),
                "Selection Box".to_owned(),
            ],
            assets: vec![
                "Fluent 2 Icons".to_owned(),
                "Surface Tokens".to_owned(),
                "Typography Ramp".to_owned(),
            ],
            last_action: "Ready · Alt+Click solo/invert · Right-click menu · Drag >4dp".to_owned(),
            panel_rects: std::cell::RefCell::new(Vec::new()),
        }
    }
}

impl PanelStackDemoState {
    #[must_use]
    pub fn ordered_items(&self) -> Vec<unbound_widgets::panel_stack::PanelStackItem> {
        let ids = self.stack.ordered_ids(&self.items);
        ids.into_iter()
            .filter_map(|id| self.items.iter().find(|it| it.id == id).cloned())
            .collect()
    }

    pub fn add_trailing_item(&mut self, panel_id: &str) {
        match panel_id {
            "layers" => {
                let idx = self.layers.len() + 1;
                self.layers.push(format!("Layer {idx:02}"));
                self.last_action = format!("Added Layer {idx:02} (header_trailing isolated)");
            }
            "assets" => {
                let idx = self.assets.len() + 1;
                self.assets.push(format!("Asset Pack {idx:02}"));
                self.last_action = format!("Added Asset Pack {idx:02} (header_trailing isolated)");
            }
            _ => {}
        }
    }

    #[must_use]
    pub fn trailing_count(&self, panel_id: &str) -> Option<usize> {
        match panel_id {
            "layers" => Some(self.layers.len()),
            "assets" => Some(self.assets.len()),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct WorkspaceSpacesDemoState {
    pub manager: WorkspaceSpaceManager,
    pub active_space: usize,
    pub space_tabs: Vec<Vec<WorkspaceSpaceTab>>,
    pub active_tabs: Vec<usize>,
    pub vertical_tabs: bool,
    pub next_tab_id: u64,
    pub last_action: String,
}

impl Default for WorkspaceSpacesDemoState {
    fn default() -> Self {
        let policy = WorkspacePolicy::default();
        let mut base_ws = Workspace::new(WindowId::new(1), true, ContentId::new(1), policy.clone());
        let gid = base_ws.focused_group_id();
        let _ = base_ws.add_tab(gid, ContentId::new(2), false);
        let _ = base_ws.add_tab(gid, ContentId::new(3), false);

        let mut manager = WorkspaceSpaceManager::new(WindowId::new(1), &base_ws);
        let _ = manager.create_space_with_default_tab(
            "Design",
            WorkspaceSpaceIcon::Sparkles,
            TabGroupColor::Purple,
            ContentId::new(20),
            &policy,
        );
        let _ = manager.create_space_with_default_tab(
            "Backend",
            WorkspaceSpaceIcon::Code,
            TabGroupColor::Teal,
            ContentId::new(30),
            &policy,
        );

        let space_tabs = vec![
            vec![
                WorkspaceSpaceTab {
                    id: 1,
                    title: "Overview".to_owned(),
                    group_color: TabGroupColor::Blue,
                },
                WorkspaceSpaceTab {
                    id: 2,
                    title: "API Spec".to_owned(),
                    group_color: TabGroupColor::Purple,
                },
                WorkspaceSpaceTab {
                    id: 3,
                    title: "Runtime".to_owned(),
                    group_color: TabGroupColor::Teal,
                },
            ],
            vec![
                WorkspaceSpaceTab {
                    id: 20,
                    title: "Tokens".to_owned(),
                    group_color: TabGroupColor::Purple,
                },
                WorkspaceSpaceTab {
                    id: 21,
                    title: "Icons".to_owned(),
                    group_color: TabGroupColor::Pink,
                },
            ],
            vec![
                WorkspaceSpaceTab {
                    id: 30,
                    title: "Scheduler".to_owned(),
                    group_color: TabGroupColor::Teal,
                },
                WorkspaceSpaceTab {
                    id: 31,
                    title: "Shaders".to_owned(),
                    group_color: TabGroupColor::Orange,
                },
            ],
        ];

        Self {
            manager,
            active_space: 0,
            active_tabs: vec![0; space_tabs.len()],
            space_tabs,
            vertical_tabs: true,
            next_tab_id: 4,
            last_action: "Ready".to_owned(),
        }
    }
}

impl WorkspaceSpacesDemoState {
    #[must_use]
    pub fn current_tabs(&self) -> &[WorkspaceSpaceTab] {
        self.space_tabs
            .get(self.active_space)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    #[must_use]
    pub fn current_active_tab(&self) -> usize {
        let len = self.current_tabs().len();
        if len == 0 {
            return 0;
        }
        self.active_tabs
            .get(self.active_space)
            .copied()
            .unwrap_or(0)
            .min(len - 1)
    }

    pub fn select_space(&mut self, idx: usize) {
        let count = self.manager.spaces().len();
        if count == 0 {
            return;
        }
        let target = idx.min(count - 1);
        self.active_space = target;
        if let Some(sp) = self.manager.spaces().get(target) {
            self.last_action = format!("Switched to {}", sp.name);
        }
    }

    pub fn select_tab(&mut self, tab_idx: usize) {
        let tabs = self.current_tabs();
        if tab_idx < tabs.len() {
            let title = tabs[tab_idx].title.clone();
            if let Some(slot) = self.active_tabs.get_mut(self.active_space) {
                *slot = tab_idx;
            }
            self.last_action = format!("Active tab: {title}");
        }
    }

    pub fn add_tab(&mut self) {
        const MAX_TABS_PER_SPACE: usize = 8;
        let Some(tabs) = self.space_tabs.get_mut(self.active_space) else {
            return;
        };
        if tabs.len() >= MAX_TABS_PER_SPACE {
            self.last_action = "Tab limit reached (8)".to_owned();
            return;
        }
        let presets = TabGroupColor::presets();
        let color = presets[(self.next_tab_id as usize) % presets.len()];
        let id = self.next_tab_id;
        self.next_tab_id = self.next_tab_id.saturating_add(1);
        let title = format!("Tab {id}");
        tabs.push(WorkspaceSpaceTab {
            id,
            title: title.clone(),
            group_color: color,
        });
        let new_idx = tabs.len() - 1;
        if let Some(slot) = self.active_tabs.get_mut(self.active_space) {
            *slot = new_idx;
        }
        self.last_action = format!("Added {title}");
    }

    pub fn toggle_orientation(&mut self) {
        self.vertical_tabs = !self.vertical_tabs;
        self.last_action = if self.vertical_tabs {
            "Strip: Vertical".to_owned()
        } else {
            "Strip: Horizontal".to_owned()
        };
    }
}

#[derive(Debug)]
pub struct ResizablePopupDemoState {
    pub store: unbound_app::PopupSizeStore,
    pub session: unbound_app::PopupResizeSession,
    pub last_feedback: String,
    pub reset_count: u32,
    pub scope_release_count: u32,
}

impl Default for ResizablePopupDemoState {
    fn default() -> Self {
        Self {
            store: unbound_app::PopupSizeStore::new(),
            session: unbound_app::PopupResizeSession::new(),
            last_feedback: "Ready · drag edges/corners or double-click any handle to reset"
                .to_owned(),
            reset_count: 0,
            scope_release_count: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PresenceDynamicSplitDemoState {
    pub popup_motion: unbound_anim::PopupSlideMotion,
    pub popup_open: bool,
    pub modal_dropdown_open: bool,
    pub split_vertical: bool,
    pub split_crossfade: f32,
    pub dynamic_panes: Vec<&'static str>,
    pub ghost_policy: unbound_anim::GhostPolicy,
    pub suppression: unbound_anim::PresenceSuppressionReason,
    pub disable_movement: bool,
    pub disable_fade: bool,
    pub reduced_motion: bool,
}

impl Default for PresenceDynamicSplitDemoState {
    fn default() -> Self {
        Self {
            popup_motion: unbound_anim::PopupSlideMotion::settled(
                unbound_anim::SlideEdge::FromTop,
                true,
                unbound_anim::MotionCategory::Movement,
            ),
            popup_open: true,
            modal_dropdown_open: true,
            split_vertical: false,
            split_crossfade: 1.0,
            dynamic_panes: vec!["A", "B", "C"],
            ghost_policy: unbound_anim::GhostPolicy::ShellPlaceholder,
            suppression: unbound_anim::PresenceSuppressionReason::NONE,
            disable_movement: false,
            disable_fade: false,
            reduced_motion: false,
        }
    }
}

impl PresenceDynamicSplitDemoState {
    pub fn motion_policy(&self) -> unbound_anim::MotionPolicy {
        use unbound_anim::{CategoryMotionPolicy, MotionCategory, MotionPolicy};
        let mut policy = if self.reduced_motion {
            MotionPolicy::reduced()
        } else {
            MotionPolicy::normal()
        };
        if self.disable_movement {
            policy = policy.with_category(
                MotionCategory::Movement,
                CategoryMotionPolicy::new(false, 1.0),
            );
        }
        if self.disable_fade {
            policy = policy.with_category(
                MotionCategory::SurfaceFade,
                CategoryMotionPolicy::new(false, 1.0),
            );
        }
        policy
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let policy = self.motion_policy();
        let mut active = self
            .popup_motion
            .step_with_suppression(
                dt,
                unbound_anim::MotionCategory::Movement,
                policy,
                self.suppression,
            )
            .keep_animating;
        if self.split_crossfade < 1.0 {
            if !self.suppression.is_empty()
                || policy.should_snap_for(unbound_anim::MotionCategory::SurfaceFade, false)
            {
                self.split_crossfade = 1.0;
            } else {
                let eff_dt = policy.effective_dt_for(unbound_anim::MotionCategory::SurfaceFade, dt);
                self.split_crossfade = (self.split_crossfade + eff_dt / 0.160).min(1.0);
                if self.split_crossfade < 1.0 {
                    active = true;
                }
            }
        }
        active
    }
}

#[derive(Debug, Clone)]
pub struct IconMotionDemoState {
    pub password_revealed: bool,
    pub sort_col: usize,
    pub sort_dir: u8,
    pub copied: bool,
    pub rating_stars: u8,
    pub expander_open: bool,
    pub table_offset: usize,
    pub damage_overlay: bool,
    pub active_hover_count: usize,
    pub tracked_slot_count: usize,
    pub has_continuous: bool,
}

impl Default for IconMotionDemoState {
    fn default() -> Self {
        Self {
            password_revealed: false,
            sort_col: 0,
            sort_dir: 1,
            copied: false,
            rating_stars: 4,
            expander_open: false,
            table_offset: 0,
            damage_overlay: false,
            active_hover_count: 0,
            tracked_slot_count: 0,
            has_continuous: false,
        }
    }
}

#[derive(Debug)]
pub struct DemoState {
    pub text: TextEditor,
    pub dropdown_open: bool,
    pub modal_open: bool,
    pub toggle_a: bool,
    pub toggle_b: bool,
    pub toggle_c: bool,
    pub radio_choice: usize,
    pub pill_choice: usize,
    pub sliders: [f32; 3],
    pub drag_order: Vec<usize>,
    pub drag_active: Option<usize>,
    pub drag_position: Option<Vec2>,
    pub list_scroll: [f32; 2],
    pub list_selected: [Option<usize>; 2],
    pub virtual_lists: [VirtualList; 2],
    pub virtual_updates: [WindowUpdate; 2],
    pub asset_hub: Option<AssetHub>,
    pub asset_ids: Vec<AssetId>,
    pub asset_ring: StagingRing,
    pub parity_report: Option<crate::pages::parity_report::ParityReport>,
    pub parity_reload: bool,
    pub canvas_pan: Vec2,
    pub canvas_zoom: f32,
    pub marquee: Option<(Vec2, Vec2)>,
    pub selected_nodes: [bool; 12],
    pub history: Vec<&'static str>,
    pub history_index: usize,
    pub undo_stack: UndoStack,
    pub spring: Spring,
    pub pill_spring: Spring,
    pub spring_high: bool,
    pub collapsible_pane: unbound_anim::CollapsiblePaneAnimator,
    pub collapsible_tree: unbound_widgets::TreeViewState,
    pub collapsible_ratio: f32,
    pub presence_split: PresenceDynamicSplitDemoState,
    pub icon_motion: IconMotionDemoState,
    pub a11y_focus: usize,
    pub frame_ms: f32,
    pub fps: f32,
    pub upload_bytes: u32,
    pub primitive_count: u32,
    pub draw_calls: u32,
    pub elapsed: f32,
    pub clicks: u32,
    pub i18n_counter: u32,
    pub selected_icon: usize,
    pub selected_subsystem: usize,
    pub progress_bar: ProgressState,
    pub shortcut_registry: unbound_input::CommandRegistry,
    pub shortcut_overrides: unbound_input::KeymapOverrides,
    pub shortcut_manager: unbound_widgets::ShortcutManagerState,
    pub progress_ring: ProgressState,
    pub frame_history: VecDeque<FrameSample>,
    pub curve_editor: CurveEditorState,
    pub workspace_spaces: WorkspaceSpacesDemoState,
    pub panel_stack: PanelStackDemoState,
    pub resizable_popups: ResizablePopupDemoState,
    pub multi_wipe: MultiLayerWipeDemoState,
}

#[derive(Clone, Debug)]
pub struct MultiLayerWipeDemoState {
    pub controller: RefCell<unbound_ui::widgets::MultiLayerWipeController>,
    pub stage_rect: Cell<Rect>,
    pub synced_knobs: Cell<(usize, usize, usize, i32)>,
}

impl Default for MultiLayerWipeDemoState {
    fn default() -> Self {
        let mut ctrl = unbound_ui::widgets::MultiLayerWipeController::new(3);
        let _ = ctrl.state_mut().set_theta_rad(15.0_f32.to_radians());
        Self {
            controller: RefCell::new(ctrl),
            stage_rect: Cell::new(Rect::ZERO),
            synced_knobs: Cell::new((0, 3, 0, 15)),
        }
    }
}

impl Default for DemoState {
    fn default() -> Self {
        let mut spring = Spring::new(SpringPreset::Snappy, 0.0);
        spring.set_target(0.0);
        let mut pill_spring = Spring::new(SpringPreset::Snappy, 1.0);
        pill_spring.snap_to(1.0);
        Self {
            text: TextEditor::new("Unbound UI"),
            dropdown_open: false,
            modal_open: false,
            toggle_a: true,
            toggle_b: false,
            toggle_c: true,
            radio_choice: 0,
            pill_choice: 1,
            sliders: [0.62, 0.35, 0.8],
            drag_order: vec![0, 1, 2, 3],
            drag_active: None,
            drag_position: None,
            list_scroll: [0.0, 0.0],
            list_selected: [Some(2), Some(2)],
            virtual_lists: [VirtualList::new(32.0, 0.25), VirtualList::new(32.0, 0.25)],
            virtual_updates: [WindowUpdate::default(), WindowUpdate::default()],
            asset_hub: None,
            asset_ids: Vec::new(),
            asset_ring: StagingRing::new(4096, 3),
            parity_report: None,
            parity_reload: false,
            canvas_pan: Vec2::new(18.0, 12.0),
            canvas_zoom: 1.0,
            marquee: None,
            selected_nodes: [false; 12],
            history: vec!["Open canvas", "Add node", "Move node"],
            history_index: 3,
            undo_stack: {
                let mut stack = UndoStack::new(64);
                for (i, label) in ["Open canvas", "Add node", "Move node"].iter().enumerate() {
                    stack.begin(TransactionKind::Discrete, label, i as f64);
                    stack.record_exist(
                        i as u32,
                        false,
                        unbound_math::Rect::new(i as f32 * 40.0, 0.0, 124.0, 60.0),
                        i as f64,
                    );
                    stack.commit();
                }
                stack
            },
            spring,
            pill_spring,
            spring_high: false,
            collapsible_pane: unbound_anim::CollapsiblePaneAnimator::settled(1.0),
            presence_split: PresenceDynamicSplitDemoState::default(),
            collapsible_tree: {
                let mut tree = unbound_widgets::TreeViewState::new(28.0);
                let roots = collapsible_demo_tree_roots();
                tree.rebuild(&roots, collapsible_demo_tree_children);
                tree.set_row_label(1, "Core Crates");
                tree.set_row_label(2, "unbound-anim");
                tree.set_row_label(3, "unbound-widgets");
                tree.set_row_label(4, "unbound-app");
                tree.set_row_label(5, "Rendering");
                tree.set_row_label(6, "Vulkan SDF");
                tree.set_row_label(7, "Glyph Atlas");
                tree.set_row_label(8, "Showcase");
                tree.set_row_label(9, "Motion Lab");
                tree.set_row_label(10, "Parity Diff");
                tree.set_expanded(1, true, &roots, collapsible_demo_tree_children);
                tree.snap_chevron_animations();
                tree
            },
            collapsible_ratio: 0.36,
            icon_motion: IconMotionDemoState::default(),
            a11y_focus: 0,
            frame_ms: 4.2,
            fps: 120.0,
            upload_bytes: 0,
            primitive_count: 0,
            draw_calls: 4,
            elapsed: 0.0,
            clicks: 0,
            i18n_counter: 0,
            selected_icon: 0,
            selected_subsystem: 0,
            progress_bar: ProgressState::new(),
            shortcut_registry: unbound_input::CommandRegistry::with_builtin_defaults(),
            shortcut_overrides: unbound_input::KeymapOverrides::new(),
            shortcut_manager: unbound_widgets::ShortcutManagerState::new(),
            progress_ring: ProgressState::new(),
            frame_history: VecDeque::new(),
            curve_editor: CurveEditorState::new(),
            workspace_spaces: WorkspaceSpacesDemoState::default(),
            panel_stack: PanelStackDemoState::default(),
            resizable_popups: ResizablePopupDemoState::default(),
            multi_wipe: MultiLayerWipeDemoState::default(),
        }
    }
}

impl DemoState {
    pub fn set_pill(&mut self, index: usize) {
        self.pill_choice = index;
        self.pill_spring.set_target(index as f32);
    }

    pub fn poll_assets(&mut self, text: &mut unbound_text::TextEngine) {
        let hub = self.asset_hub.get_or_insert_with(AssetHub::new);
        if self.asset_ids.is_empty() {
            let palette_rgba: [[u8; 4]; 5] = [
                [88, 130, 245, 255],
                [64, 196, 140, 255],
                [242, 169, 64, 255],
                [164, 118, 242, 255],
                [72, 184, 212, 255],
            ];
            for idx in 0..10 {
                let color = palette_rgba[idx % palette_rgba.len()];
                let png_bytes = procedural_tile_png(16, 16, color);
                if let Ok(staging_ref) = self.asset_ring.write(&png_bytes) {
                    let _ = staging_ref;
                }
                self.asset_ids.push(hub.request_png(png_bytes));
            }
            self.asset_ring.begin_frame();
        }
        let _ = hub.poll(text);
    }

    pub fn poll_parity(&mut self, text: &mut unbound_text::TextEngine) {
        let hub = self.asset_hub.get_or_insert_with(AssetHub::new);
        if self.parity_reload || self.parity_report.is_none() {
            let previous = self.parity_report.take();
            self.parity_report = Some(crate::pages::parity_report::ParityReport::load(
                hub,
                previous.as_ref(),
            ));
            self.parity_reload = false;
        }
        let _ = hub.poll(text);
    }

    pub fn take_asset_uploads(&mut self) -> Vec<unbound_gpu::atlas::AtlasUpload> {
        self.asset_hub
            .as_mut()
            .map(|hub| hub.take_uploads())
            .unwrap_or_default()
    }
}

fn procedural_tile_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        if let Ok(mut writer) = encoder.write_header() {
            let mut pixels = Vec::with_capacity((width * height * 4) as usize);
            for y in 0..height {
                for x in 0..width {
                    let checker = ((x / 4 + y / 4) % 2) == 0;
                    let shade = if checker { 1.0 } else { 0.78 };
                    pixels.push((f32::from(rgba[0]) * shade) as u8);
                    pixels.push((f32::from(rgba[1]) * shade) as u8);
                    pixels.push((f32::from(rgba[2]) * shade) as u8);
                    pixels.push(rgba[3]);
                }
            }
            let _ = writer.write_image_data(&pixels);
        }
    }
    bytes
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum NavTreeMode {
    #[default]
    ByCategory,
    ByOrigin,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CustomViewportKnobValues {
    pub palette: ShowcaseViewportPalette,
    pub msaa: unbound_gpu::ViewportMsaa,
    pub render_scale: f32,
    pub animate: bool,
    pub transparent_bg: bool,
    pub interactive: bool,
    pub disabled: bool,
    pub opacity: f32,
    pub border_width: f32,
}

#[derive(Debug, Clone)]
pub struct CustomViewportDemoState {
    pub viewport_id: unbound_gpu::ViewportId,
    pub pass_state: Arc<Mutex<ShowcaseViewportPassState>>,
    pub vram_bytes: Arc<AtomicU64>,
    pub attach_count: Arc<AtomicU64>,
    pub last_viewport_rect: Cell<Option<Rect>>,
    pub hud_clicks: u32,
    pub viewport_clicks: u32,
    pub registered_config: Option<(unbound_gpu::ViewportMsaa, bool, bool)>,
    pub registered: bool,
}

impl Default for CustomViewportDemoState {
    fn default() -> Self {
        Self {
            viewport_id: SHOWCASE_CUSTOM_VIEWPORT_ID,
            pass_state: Arc::new(Mutex::new(ShowcaseViewportPassState::default())),
            vram_bytes: Arc::new(AtomicU64::new(0)),
            attach_count: Arc::new(AtomicU64::new(0)),
            last_viewport_rect: Cell::new(None),
            hud_clicks: 0,
            viewport_clicks: 0,
            registered_config: None,
            registered: false,
        }
    }
}

impl CustomViewportDemoState {
    #[must_use]
    pub fn reported_vram_bytes(&self) -> u64 {
        self.vram_bytes.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn attach_count(&self) -> u64 {
        self.attach_count.load(Ordering::Relaxed)
    }

    pub fn advance_phase(&self, delta_rad: f32) {
        if let Ok(mut guard) = self.pass_state.lock() {
            guard.phase = (guard.phase + delta_rad).rem_euclid(core::f32::consts::TAU);
        }
    }

    #[must_use]
    pub fn phase(&self) -> f32 {
        self.pass_state.lock().map(|g| g.phase).unwrap_or(0.0)
    }

    pub fn reset_gpu_sync(&mut self) {
        self.registered = false;
        self.registered_config = None;
    }
}

#[derive(Debug)]
pub struct GalleryState {
    pub active_page: PageId,
    pub backdrop_selection: BackdropSelection,
    pub backdrop_combination: BackdropCombination,
    pub backdrop_plan: BackdropPlan,
    pub premultiplied_alpha_supported: bool,
    pub accent_policy_export: bool,
    pub backdrop_accent_tint: u32,
    pub backdrop_strength: f32,
    pub window_active: bool,
    pub windows_build: Option<u32>,
    pub window_screen_rect: Option<unbound_platform::ScreenRect>,
    pub active_component: Option<WidgetCatalogId>,
    pub active_category: Option<ControlCategory>,
    pub nav_tree_mode: NavTreeMode,
    pub active_origin: Option<ControlOrigin>,
    pub control_origin_filter: Option<ControlClass>,
    pub control_specific_origin_filter: Option<ControlOrigin>,
    pub include_planned_controls: bool,
    pub active_roadmap: Option<usize>,
    pub recent_controls: VecDeque<WidgetCatalogId>,
    pub favorite_controls: Vec<WidgetCatalogId>,
    pub home_quick_tab: u8,
    pub parity_inspector: ParityInspectorState,
    pub search: ShowcaseSearchBox,
    pub search_history_targets: HashMap<String, SearchHit>,
    pub editor_views: [core::cell::Cell<f32>; 3],
    pub ime_anchor: core::cell::Cell<Vec2>,
    pub locale: Locale,
    pub i18n: I18nBundle,
    pub lang_dropdown_open: bool,
    pub zoom_dropdown_open: bool,
    pub theme: ThemeKind,
    pub system_dark: bool,
    pub system_accent: Option<unbound_math::Color>,
    pub system_transparency_enabled: bool,
    pub settings_controller: SettingsController,
    pub reset_bridge: unbound_ui::reset::InMemoryResetBridge,
    pub external_popup_demo: crate::pages::settings::ExternalPopupDemoState,
    pub custom_ui_scale: Option<f32>,
    pub zoom_step: usize,
    pub pixel_snap: bool,
    pub fps_limit: u32,
    pub fps_input: TextEditor,
    pub show_hud: bool,
    pub show_devtools: bool,
    pub perf: unbound_app::PerformanceCollector,
    pub content_scroll: f32,
    pub knobs: HashMap<u32, f32>,
    pub expanded_code: HashSet<(u8, u8)>,
    pub demo: DemoState,
    pub sandbox: ComponentSandboxState,
    pub text_render: crate::pages::text_render::TextRenderPageState,
    pub tray: TrayDemoState,
    pub custom_viewport: CustomViewportDemoState,
    pub list_transitions: core::cell::RefCell<crate::list_transitions::ShowcaseListTransitions>,
    pub path_picker_demo: crate::pages::path_picker::PathPickerDemoState,
    pub dag_table_demo: crate::pages::dag_table::DagTableDemoState,
    pub revision: u64,
    animation_clock: f32,
}

impl Default for GalleryState {
    fn default() -> Self {
        let backdrop_selection = BackdropSelection::new(MaterialKind::Mica, BackdropSource::Auto);
        Self {
            active_page: PageId::Home,
            backdrop_combination: resolve_combination(
                backdrop_selection,
                &BackdropCapabilities {
                    windows_build: None,
                    premultiplied_alpha_supported: false,
                    accent_policy_export: false,
                },
            ),
            backdrop_selection,
            backdrop_plan: BackdropPlan::default(),
            premultiplied_alpha_supported: false,
            accent_policy_export: false,
            backdrop_accent_tint: DEFAULT_ACRYLIC_TINT_ARGB,
            backdrop_strength: DEFAULT_BACKDROP_STRENGTH,
            window_active: true,
            windows_build: None,
            window_screen_rect: None,
            active_component: None,
            active_category: None,
            nav_tree_mode: NavTreeMode::ByCategory,
            active_origin: None,
            control_origin_filter: None,
            control_specific_origin_filter: None,
            include_planned_controls: true,
            active_roadmap: None,
            recent_controls: VecDeque::new(),
            favorite_controls: Vec::new(),
            home_quick_tab: 0,
            parity_inspector: ParityInspectorState::default(),
            search: ShowcaseSearchBox::default(),
            search_history_targets: HashMap::new(),
            editor_views: core::array::from_fn(|_| core::cell::Cell::new(200.0)),
            ime_anchor: core::cell::Cell::new(Vec2::new(24.0, 60.0)),
            locale: Locale::EnUs,
            i18n: build_showcase_i18n(Locale::EnUs),
            lang_dropdown_open: false,
            zoom_dropdown_open: false,
            theme: ThemeKind::Dark,
            system_dark: true,
            system_accent: None,
            system_transparency_enabled: true,
            settings_controller: crate::pages::settings::build_showcase_settings_controller(),
            reset_bridge: unbound_ui::reset::InMemoryResetBridge::new(),
            external_popup_demo: crate::pages::settings::ExternalPopupDemoState::default(),
            custom_ui_scale: None,
            zoom_step: 0,
            pixel_snap: true,
            fps_limit: 120,
            fps_input: TextEditor::new("120"),
            show_hud: false,
            show_devtools: false,
            perf: {
                let mut collector = unbound_app::PerformanceCollector::new();
                collector.set_fps_limit(120);
                collector.monitor_state.mode = unbound_widgets::PerformanceMonitorMode::Compact;
                collector
            },
            content_scroll: 0.0,
            knobs: HashMap::new(),
            expanded_code: HashSet::new(),
            demo: DemoState::default(),
            sandbox: ComponentSandboxState::default(),
            text_render: crate::pages::text_render::TextRenderPageState::default(),
            tray: TrayDemoState::default(),
            custom_viewport: CustomViewportDemoState::default(),
            list_transitions: core::cell::RefCell::new(
                crate::list_transitions::ShowcaseListTransitions::new(),
            ),
            path_picker_demo: crate::pages::path_picker::PathPickerDemoState::default(),
            dag_table_demo: crate::pages::dag_table::DagTableDemoState::default(),
            revision: 1,
            animation_clock: 0.0,
        }
    }
}

#[must_use]
pub fn build_showcase_i18n(locale: Locale) -> I18nBundle {
    let mut bundle = I18nBundle::with_locale(locale);
    bundle.register_bilingual(&[
        ("app.title", "Unbound UI Gallery", "Unbound UI 组件展厅"),
        ("a11y.toggle_nav", "Toggle navigation", "折叠或展开导航栏"),
        (
            "a11y.search",
            "Search controls, crates and features",
            "搜索组件、模块与特性",
        ),
        ("a11y.lang_selector", "Language selector", "界面语言选择器"),
        ("a11y.toggle_theme", "Toggle theme", "切换主题"),
        (
            "a11y.zoom_selector",
            "Window scale selector",
            "窗口缩放选择器",
        ),
        (
            "a11y.pixel_snap",
            "Pixel Snap (align layout to physical pixels)",
            "像素对齐（Pixel Snap，贴合物理像素网格）",
        ),
        (
            "a11y.hud",
            "Toggle live FPS HUD overlay",
            "切换实时帧率 HUD 浮窗",
        ),
        (
            "tooltip.pixel_snap.on",
            "Pixel Snap: On — Align geometry to physical pixels",
            "像素对齐：已开启 — 几何边界贴合物理像素网格",
        ),
        (
            "tooltip.pixel_snap.off",
            "Pixel Snap: Off — Allow subpixel layout coordinates",
            "像素对齐：已关闭 — 允许亚像素坐标排版",
        ),
        (
            "tooltip.hud.on",
            "FPS HUD Overlay: On — Hide floating frame-rate & frame-time HUD",
            "实时帧率 HUD 浮窗：已开启 — 隐藏悬浮帧率与耗时面板",
        ),
        (
            "tooltip.hud.off",
            "FPS HUD Overlay: Off — Show floating frame-rate & frame-time HUD",
            "实时帧率 HUD 浮窗：已关闭 — 显示悬浮帧率与耗时面板",
        ),
        (
            "tooltip.nav_toggle",
            "Toggle navigation pane",
            "展开或折叠侧边导航栏",
        ),
        (
            "a11y.back_from_settings",
            "Return to previous page",
            "返回上一页",
        ),
        (
            "tooltip.nav_toggle.back",
            "Return to previous page",
            "返回上一页",
        ),
        (
            "tooltip.update_available",
            "Update available — click to review",
            "有新版本可用 — 点击查看更新说明",
        ),
        (
            "tooltip.update_badge",
            "Update status — click to review",
            "更新状态 — 点击查看更新说明",
        ),
        (
            "tooltip.update_downloading_bg",
            "Downloading update in background — click to review",
            "正在后台下载更新 — 点击查看进度",
        ),
        (
            "tooltip.update_downloading",
            "Downloading update — click to review",
            "正在下载更新 — 点击查看进度",
        ),
        (
            "tooltip.update_ready",
            "Update ready — click to restart",
            "更新已就绪 — 点击重启安装",
        ),
        (
            "tooltip.theme.cycle_light",
            "Theme: Light (click for Dark)",
            "主题：浅色（点击切换为深色）",
        ),
        (
            "tooltip.theme.cycle_dark",
            "Theme: Dark (click for Follow system)",
            "主题：深色（点击切换为跟随系统）",
        ),
        (
            "tooltip.theme.cycle_system_dark",
            "Theme: Follow system (Dark · click for High contrast)",
            "主题：跟随系统（深色 · 点击切换为高对比度）",
        ),
        (
            "tooltip.theme.cycle_system_light",
            "Theme: Follow system (Light · click for High contrast)",
            "主题：跟随系统（浅色 · 点击切换为高对比度）",
        ),
        (
            "tooltip.theme.cycle_high_contrast",
            "Theme: High contrast (click for Light)",
            "主题：高对比度（点击切换为浅色）",
        ),
        (
            "tooltip.search",
            "Open Command Palette (Ctrl+K)",
            "打开命令面板（Ctrl+K）",
        ),
        (
            "tooltip.footer.telemetry",
            "Open Engine Telemetry page — Full GPU, layout & memory diagnostics",
            "打开引擎性能遥测页 — 查看完整 GPU、布局与内存诊断图表",
        ),
        (
            "tooltip.footer.settings",
            "Open Settings & About page",
            "打开设置与关于页面",
        ),
        (
            "tooltip.lang_menu",
            "Switch interface language",
            "切换界面语言",
        ),
        (
            "tooltip.zoom_menu",
            "Adjust interface scale",
            "调整界面缩放比例",
        ),
        (
            "tooltip.search.label",
            "Open Command Palette",
            "打开命令面板",
        ),
        ("tooltip.window.minimize", "Minimize", "最小化"),
        ("tooltip.window.maximize", "Maximize", "最大化"),
        ("tooltip.window.restore", "Restore Down", "向下还原"),
        ("tooltip.window.close", "Close", "关闭"),
        (
            "tooltip.code.expand",
            "Expand source code & accessibility",
            "展开源码与无障碍面板",
        ),
        (
            "tooltip.code.collapse",
            "Collapse source code & accessibility",
            "收起源码与无障碍面板",
        ),
        ("tooltip.placement.top", "Top", "上方"),
        ("tooltip.placement.top_start", "Top-Start", "左上"),
        ("tooltip.placement.top_end", "Top-End", "右上"),
        ("tooltip.placement.bottom", "Bottom", "下方"),
        ("tooltip.placement.bottom_start", "Bottom-Start", "左下"),
        ("tooltip.placement.bottom_end", "Bottom-End", "右下"),
        ("tooltip.placement.left", "Left", "左侧"),
        ("tooltip.placement.left_start", "Left-Start", "左上侧"),
        ("tooltip.placement.left_end", "Left-End", "左下侧"),
        ("tooltip.placement.right", "Right", "右侧"),
        ("tooltip.placement.right_start", "Right-Start", "右上侧"),
        ("tooltip.placement.right_end", "Right-End", "右下侧"),
        ("tooltip.demo.tl.title", "Command Palette", "命令面板"),
        (
            "tooltip.demo.tl.desc",
            "Auto-flips inside top-left edge",
            "贴近左上角自动向窗口内翻转",
        ),
        (
            "tooltip.demo.tr.plain",
            "Win11 Plain Tooltip · Clamped inside top-right edge",
            "Win11 纯文本提示 · 贴近右上边界自动钳制",
        ),
        (
            "tooltip.demo.center.title",
            "Rich Content Tooltip",
            "富内容组合提示",
        ),
        (
            "tooltip.demo.center.desc",
            "Icon, title, description & Kbd badge",
            "组合图标、标题、正文与按键帽徽章",
        ),
        (
            "tooltip.demo.bl.plain",
            "Win11 Plain Tooltip · Flips upward from bottom edge",
            "Win11 纯文本提示 · 底部空间不足时向上翻转",
        ),
        ("tooltip.demo.br.title", "Pixel Snap Alignment", "像素网格对齐"),
        (
            "tooltip.demo.br.desc",
            "Clamped within bottom-right corner",
            "贴近右下角自动防溢出钳制",
        ),
        (
            "tooltip.demo.hint",
            "Hover any button · Win11 plain & rich tooltips (Icon + Title + Body + Kbd) auto-flip in-window",
            "悬停任意按钮 · Win11 纯文本与富内容气泡（图标 + 标题 + 正文 + 快捷键徽章）自动防溢出定位",
        ),
        ("tooltip.demo.kind.plain", "Plain", "纯文本"),
        ("tooltip.demo.kind.rich", "Rich", "富内容"),
        (
            "a11y.code_and_a11y",
            "Code and accessibility",
            "源码与无障碍信息",
        ),
        ("top.search.short", "Search…", "搜索…"),
        (
            "top.search.placeholder",
            "Search controls, crates, features…",
            "搜索组件、模块或特性…",
        ),
        ("top.theme.light", "Light", "浅色"),
        ("top.theme.dark", "Dark", "深色"),
        ("nav.home", "Home", "首页"),
        ("nav.group.design_guidance", "Design Guidance", "设计指南"),
        ("nav.group.feature_labs", "Feature Labs", "专题实验室"),
        ("nav.footer.telemetry", "Engine Telemetry", "引擎性能遥测"),
        ("nav.footer.settings", "Settings", "设置"),
        ("page.options", "Options", "可调参数"),
        (
            "page.code_bar",
            "Rust · ABI · accessibility",
            "Rust 源码 · ABI · 无障碍支持",
        ),
        ("page.source", "Source", "源码实现"),
        ("hud.title", "Live frame", "实时帧遥测"),
        ("hud.frame", "Frame", "帧耗时"),
        ("hud.fps", "FPS", "帧率"),
        ("hud.prims", "Prims", "图元"),
        ("hud.glyphs", "Glyphs", "字形"),
        ("hud.cards", "Cards", "卡片"),
        ("hud.limit", "Limit", "帧率上限"),
        ("hud.uncapped", "uncapped", "无限制"),
        (
            "search.palette_title",
            "Command palette · Ctrl+K",
            "命令面板 · Ctrl+K",
        ),
        ("search.matches", "Matches", "匹配结果"),
        (
            "search.hint",
            "Try “Button”, “MTSDF”, “Quadtree”, “DnD”…",
            "试试输入 “Button”、“MTSDF”、“四叉树”、“拖放”…",
        ),
        (
            "search.empty",
            "No controls match that query.",
            "未找到匹配的页面或组件。",
        ),
        ("home.hero.title", "Unbound UI", "Unbound UI"),
        (
            "home.hero.subtitle",
            "An engine-level UI framework: GPU primitives, MTSDF text, Taffy layout, an infinite canvas and a headless verifier — built with the application you are looking at.",
            "引擎级 UI 框架：GPU 图元、MTSDF 矢量文本、Taffy 布局、无限画布与无头几何校验器 —— 全部由你眼前这个应用自举驱动。",
        ),
        ("home.hero.cta_primary", "Explore components", "浏览标准组件"),
        (
            "home.hero.cta_secondary",
            "Open canvas studio",
            "打开画布工作台",
        ),
        ("window.minimize", "Minimise window", "最小化窗口"),
        ("window.maximize", "Maximise window", "最大化窗口"),
        ("window.close", "Close window", "关闭窗口"),
        ("menu.cut", "Cut", "剪切"),
        ("menu.copy", "Copy", "复制"),
        ("menu.paste", "Paste", "粘贴"),
        ("menu.select_all", "Select all", "全选"),
        ("search.component_prefix", "Component", "组件"),
    ]);
    bundle
}

impl GalleryState {
    pub fn set_backdrop_material(&mut self, material: MaterialKind) -> bool {
        if self.backdrop_selection.material == material {
            return false;
        }
        if !self.backdrop_material_selectable(material) {
            return false;
        }
        self.backdrop_selection.material = material;
        self.bump();
        true
    }

    pub fn set_backdrop_source(&mut self, source: BackdropSource) -> bool {
        if self.backdrop_selection.source == source {
            return false;
        }
        self.backdrop_selection.source = source;
        self.bump();
        true
    }

    #[must_use]
    pub fn backdrop_capabilities(&self) -> BackdropCapabilities {
        BackdropCapabilities {
            windows_build: self.windows_build,
            premultiplied_alpha_supported: self.premultiplied_alpha_supported,
            accent_policy_export: self.accent_policy_export,
        }
    }

    pub fn set_backdrop_accent_capability(&mut self, available: bool) -> bool {
        if self.accent_policy_export == available {
            return false;
        }
        self.accent_policy_export = available;
        self.bump();
        true
    }

    pub fn set_backdrop_accent_tint(&mut self, argb: u32) -> bool {
        if self.backdrop_accent_tint == argb {
            return false;
        }
        self.backdrop_accent_tint = argb;
        self.bump();
        true
    }

    pub fn set_backdrop_strength(&mut self, strength: f32) -> bool {
        let sanitized = sanitize_backdrop_strength(strength);
        let changed = (self.backdrop_strength - sanitized).abs() > f32::EPSILON;
        self.backdrop_strength = sanitized;
        let _ = self.settings_controller.update_builtin(
            unbound_settings::BuiltinModuleId::Appearance,
            WriteUrgency::Continuous,
            |data| {
                data.appearance.backdrop_strength = sanitized;
            },
        );
        self.settings_controller
            .view_state_mut()
            .backdrop_strength_input = sanitized;
        self.knobs.insert(
            Self::knob_key(PageId::Backdrop, 0, 0),
            (sanitized * 100.0).round(),
        );
        if changed {
            self.bump();
        }
        changed
    }

    #[must_use]
    pub fn backdrop_material_selectable(&self, material: MaterialKind) -> bool {
        selectable(
            material,
            self.backdrop_selection.source,
            &self.backdrop_capabilities(),
        )
    }

    #[must_use]
    pub fn backdrop_combination_illegal(&self) -> bool {
        is_illegal_combination(self.backdrop_selection)
    }

    #[must_use]
    pub fn backdrop_native_available(&self) -> bool {
        native_available(
            self.backdrop_selection.material,
            &self.backdrop_capabilities(),
        )
    }

    pub fn apply_resolved_locale(&mut self, locale: Locale) {
        set_global_locale(locale);
        self.locale = locale;
        self.i18n.set_locale_enum(locale);
        self.lang_dropdown_open = false;
        self.bump();
    }

    pub fn set_locale(&mut self, locale: Locale) {
        let tag = locale.tag().to_owned();
        let _ = self.settings_controller.update_builtin(
            unbound_settings::BuiltinModuleId::Language,
            WriteUrgency::Discrete,
            |data| {
                data.language.locale = tag;
            },
        );
        self.apply_resolved_locale(locale);
    }

    #[must_use]
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        self.i18n.t(key)
    }

    pub fn bump(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    #[must_use]
    pub fn zoom(&self) -> f32 {
        self.custom_ui_scale
            .unwrap_or_else(|| ZOOM_STEPS[self.zoom_step.min(ZOOM_STEPS.len() - 1)])
    }

    pub fn set_editor_view(&self, id: EditorId, width: f32) {
        self.editor_views[id.index()].set(width.max(24.0));
    }

    #[must_use]
    pub fn editor_view(&self, id: EditorId) -> f32 {
        self.editor_views[id.index()].get().max(24.0)
    }

    pub fn set_ime_anchor(&self, position: Vec2) {
        self.ime_anchor.set(position);
    }

    #[must_use]
    pub fn ime_anchor(&self) -> Vec2 {
        self.ime_anchor.get()
    }

    pub fn blur_editors(&mut self) {
        self.search.blur();
        self.demo.text.blur();
        self.fps_input.blur();
        self.sandbox.blur_text_widget();
    }

    #[must_use]
    pub const fn page_template(&self) -> PageTemplate {
        match self.active_page {
            PageId::Home => PageTemplate::Landing,
            PageId::Components if self.active_component.is_none() => PageTemplate::CategoryHub,
            PageId::Parity => PageTemplate::Inspector,
            _ => PageTemplate::Workshop,
        }
    }

    pub fn navigate(&mut self, page: PageId) {
        if self.active_page != page
            || self.active_component.is_some()
            || self.active_category.is_some()
            || self.active_origin.is_some()
            || self.active_roadmap.is_some()
        {
            self.active_page = page;
            self.active_component = None;
            self.active_roadmap = None;
            self.active_category = None;
            self.active_origin = None;
            self.control_origin_filter = None;
            self.control_specific_origin_filter = None;
            self.content_scroll = 0.0;
            self.demo.modal_open = false;
            self.demo.dropdown_open = false;
            self.lang_dropdown_open = false;
            self.zoom_dropdown_open = false;
            self.blur_editors();
            self.bump();
        }
    }

    pub fn navigate_to_category(&mut self, category: Option<ControlCategory>) {
        self.active_page = PageId::Components;
        self.active_component = None;
        self.active_roadmap = None;
        self.active_category = category;
        self.active_origin = None;
        self.control_origin_filter = None;
        self.control_specific_origin_filter = None;
        self.content_scroll = 0.0;
        self.demo.modal_open = false;
        self.demo.dropdown_open = false;
        self.lang_dropdown_open = false;
        self.zoom_dropdown_open = false;
        self.blur_editors();
        self.bump();
    }

    pub fn navigate_to_origin(&mut self, origin: ControlOrigin) {
        self.active_page = PageId::Components;
        self.active_component = None;
        self.active_roadmap = None;
        self.active_category = None;
        self.active_origin = Some(origin);
        self.control_origin_filter = None;
        self.control_specific_origin_filter = Some(origin);
        self.content_scroll = 0.0;
        self.demo.modal_open = false;
        self.demo.dropdown_open = false;
        self.lang_dropdown_open = false;
        self.zoom_dropdown_open = false;
        self.blur_editors();
        self.bump();
    }

    pub fn navigate_to_roadmap(&mut self, index: usize) {
        if let Some(entry) = ControlRoadmap::ALL.get(index) {
            self.active_page = PageId::Components;
            self.active_component = None;
            self.active_roadmap = Some(index);
            self.active_category = Some(entry.category);
            self.active_origin = Some(entry.origin);
            self.content_scroll = 0.0;
            self.demo.modal_open = false;
            self.demo.dropdown_open = false;
            self.lang_dropdown_open = false;
            self.zoom_dropdown_open = false;
            self.blur_editors();
            self.bump();
        }
    }

    pub fn navigate_to_component(&mut self, id: WidgetCatalogId) {
        self.active_page = PageId::Components;
        self.active_component = Some(id);
        self.active_roadmap = None;
        self.active_category = Some(id.category());
        self.active_origin = Some(id.origin());
        self.content_scroll = 0.0;
        self.recent_controls.retain(|&existing| existing != id);
        self.recent_controls.push_front(id);
        while self.recent_controls.len() > 12 {
            self.recent_controls.pop_back();
        }
        self.demo.modal_open = false;
        self.demo.dropdown_open = false;
        self.lang_dropdown_open = false;
        self.zoom_dropdown_open = false;
        self.blur_editors();
        self.bump();
    }

    #[must_use]
    pub fn is_favorite(&self, id: WidgetCatalogId) -> bool {
        self.favorite_controls.contains(&id)
    }

    pub fn toggle_favorite(&mut self, id: WidgetCatalogId) {
        if let Some(pos) = self.favorite_controls.iter().position(|&item| item == id) {
            self.favorite_controls.remove(pos);
        } else {
            self.favorite_controls.push(id);
        }
        self.bump();
    }

    pub fn set_fps_limit(&mut self, fps: u32) {
        self.fps_limit = if fps == 0 {
            0
        } else {
            fps.max(unbound_platform::MIN_FPS_LIMIT)
        };
        self.perf.set_fps_limit(self.fps_limit);
        self.fps_input.edit.set_text(self.fps_limit.to_string());
        self.bump();
    }

    #[must_use]
    pub fn effective_fps_limit(&self) -> u32 {
        if !self.fps_input.focused {
            return self.fps_limit;
        }
        match self.fps_input.text().trim().parse::<u32>() {
            Ok(0) => 0,
            Ok(fps) => fps.max(unbound_platform::MIN_FPS_LIMIT),
            Err(_) => self.fps_limit,
        }
    }

    pub fn commit_fps_input(&mut self) {
        let parsed = self
            .fps_input
            .text()
            .trim()
            .parse::<u32>()
            .unwrap_or(self.fps_limit);
        self.set_fps_limit(parsed);
        self.fps_input.blur();
    }

    #[must_use]
    pub fn fps_preset(&self) -> Option<u8> {
        match self.fps_limit {
            60 => Some(0),
            120 => Some(1),
            144 => Some(2),
            240 => Some(3),
            0 => Some(4),
            _ => None,
        }
    }

    #[must_use]
    pub fn knob_key(page: PageId, card: usize, knob: usize) -> u32 {
        ((page.index() as u32) << 16) | ((card as u32) << 8) | knob as u32
    }

    #[must_use]
    pub fn knob(&self, page: PageId, card: usize, knob: usize, spec: &KnobSpec) -> f32 {
        self.knobs
            .get(&Self::knob_key(page, card, knob))
            .copied()
            .unwrap_or_else(|| spec.default_value())
    }

    #[must_use]
    pub fn knob_values(&self, page: PageId, card: usize, example: &ExampleDef) -> Vec<f32> {
        example
            .knobs
            .iter()
            .enumerate()
            .map(|(index, spec)| self.knob(page, card, index, spec))
            .collect()
    }

    pub fn set_knob(&mut self, page: PageId, card: usize, knob: usize, value: f32) {
        self.knobs.insert(Self::knob_key(page, card, knob), value);
        if page == PageId::DragDrop && card == 1 {
            match knob {
                0 => self.demo.workspace_spaces.vertical_tabs = value >= 0.5,
                1 => self
                    .demo
                    .workspace_spaces
                    .select_space(value.round().max(0.0) as usize),
                _ => {}
            }
        } else if page == PageId::DragDrop && card == 2 {
            use unbound_widgets::panel_stack::{PanelStackDensity, PanelStackVariant};
            match knob {
                0 => {
                    self.demo.panel_stack.variant = if value >= 0.5 {
                        PanelStackVariant::Card
                    } else {
                        PanelStackVariant::Sidebar
                    };
                    self.demo.panel_stack.last_action =
                        format!("Variant -> {:?}", self.demo.panel_stack.variant);
                }
                1 => {
                    self.demo.panel_stack.density = match value.round().clamp(0.0, 2.0) as usize {
                        0 => PanelStackDensity::Compact,
                        2 => PanelStackDensity::Spacious,
                        _ => PanelStackDensity::Balanced,
                    };
                    self.demo.panel_stack.last_action =
                        format!("Density -> {:?}", self.demo.panel_stack.density);
                }
                2 => {
                    let items = self.demo.panel_stack.items.clone();
                    let _ =
                        self.demo
                            .panel_stack
                            .stack
                            .set_exclusive_mode(value >= 0.5, None, &items);
                    self.demo.panel_stack.last_action = format!(
                        "Single-Expand -> {}",
                        if value >= 0.5 { "On" } else { "Off" }
                    );
                }
                _ => {}
            }
        } else if page == PageId::Components
            && let Some(example) = PageId::Components.examples().get(card)
        {
            match example.demo {
                crate::pages::DemoKind::Component {
                    id: WidgetCatalogId::SplitPane,
                } if knob == 1 => {
                    self.sandbox.split_pane_ratio = value.clamp(0.15, 0.85);
                }

                _ => {}
            }
        }
        self.bump();
    }

    #[must_use]
    pub fn custom_viewport_knobs(&self) -> CustomViewportKnobValues {
        let card = crate::pages::components::component_card_index(WidgetCatalogId::CustomViewport);
        let example = &PageId::Components.examples()[card];
        let read = |idx: usize| -> f32 {
            example
                .knobs
                .get(idx)
                .map_or(0.0, |spec| self.knob(PageId::Components, card, idx, spec))
        };
        let palette = ShowcaseViewportPalette::from_index(
            read(CUSTOM_VP_KNOB_PALETTE).round().max(0.0) as usize,
        );
        let msaa = if read(CUSTOM_VP_KNOB_MSAA).round().max(0.0) as usize == 1 {
            unbound_gpu::ViewportMsaa::X1
        } else {
            unbound_gpu::ViewportMsaa::X4
        };
        CustomViewportKnobValues {
            palette,
            msaa,
            render_scale: unbound_gpu::clamp_render_scale(read(CUSTOM_VP_KNOB_RENDER_SCALE)),
            animate: read(CUSTOM_VP_KNOB_ANIMATE) > 0.5,
            transparent_bg: read(CUSTOM_VP_KNOB_TRANSPARENT_BG) > 0.5,
            interactive: read(CUSTOM_VP_KNOB_INTERACTIVE) > 0.5,
            disabled: read(CUSTOM_VP_KNOB_DISABLED) > 0.5,
            opacity: read(CUSTOM_VP_KNOB_OPACITY).clamp(0.2, 1.0),
            border_width: read(CUSTOM_VP_KNOB_BORDER_WIDTH).clamp(0.0, 4.0),
        }
    }

    pub fn tick_custom_viewport(&mut self, dt: f32) -> bool {
        if self.active_page != PageId::Components
            || self.active_component != Some(WidgetCatalogId::CustomViewport)
        {
            return false;
        }
        let knobs = self.custom_viewport_knobs();
        if !knobs.animate {
            return false;
        }
        let safe_dt = if dt.is_finite() && dt > 0.0 {
            dt.min(0.1)
        } else {
            0.0
        };
        if safe_dt > 0.0 {
            self.custom_viewport.advance_phase(safe_dt * 1.6);
        }
        true
    }

    pub fn toggle_code(&mut self, page: PageId, card: u8) {
        let key = (page.index() as u8, card);
        if !self.expanded_code.remove(&key) {
            self.expanded_code.insert(key);
        }
        self.bump();
    }

    #[must_use]
    pub fn code_open(&self, page: PageId, card: u8) -> bool {
        self.expanded_code.contains(&(page.index() as u8, card))
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        self.demo.elapsed = (self.demo.elapsed + dt).rem_euclid(3600.0);
        self.demo.frame_history.push_back(FrameSample {
            ms: self.demo.frame_ms,
            upload: self.demo.upload_bytes as f32,
            draws: self.demo.draw_calls as f32,
        });
        if self.demo.frame_history.len() > FRAME_HISTORY_CAP {
            self.demo.frame_history.pop_front();
        }
        let progress_example = &PageId::Sliders.examples()[1];
        let progress_knobs = self.knob_values(PageId::Sliders, 1, progress_example);
        let paused = progress_knobs.get(1).copied().unwrap_or(0.0) > 0.5;
        let target = if paused {
            0.64
        } else {
            (self.demo.elapsed * 0.18).rem_euclid(1.0)
        };
        let demo_policy = unbound_anim::MotionPolicy::normal();
        self.demo
            .progress_bar
            .tick_with_policy(dt, Some(target), !paused, demo_policy);
        self.demo
            .progress_ring
            .tick_with_policy(dt, Some(target), !paused, demo_policy);
        let mut moving = false;
        if self.search.focused || self.demo.text.focused || self.fps_input.focused {
            self.search.tick(dt);
            self.demo.text.tick(dt);
            self.fps_input.tick(dt);
            moving = true;
        }
        self.demo.spring.step_with_category(
            dt,
            demo_policy,
            unbound_anim::MotionCategory::Movement,
        );
        if !self.demo.spring.is_settled() {
            moving = true;
        }
        self.demo.pill_spring.step_with_category(
            dt,
            demo_policy,
            unbound_anim::MotionCategory::Movement,
        );
        if !self.demo.pill_spring.is_settled() {
            moving = true;
        }
        let collapsible_example = &crate::pages::motion::SPRING_EXAMPLES[2];
        let collapsible_knobs = self.knob_values(PageId::Springs, 2, collapsible_example);
        let speed_scale = collapsible_knobs.first().copied().unwrap_or(1.0);
        let reduced_motion = collapsible_knobs.get(1).copied().unwrap_or(0.0) > 0.5;
        let collapsible_policy = unbound_anim::MotionPolicy::new(reduced_motion, speed_scale);
        if self.demo.collapsible_pane.step(dt, collapsible_policy) {
            moving = true;
        }
        if self
            .demo
            .collapsible_tree
            .step_chevron_animations(dt, collapsible_policy)
        {
            moving = true;
        }
        if self.demo.presence_split.step(dt) {
            moving = true;
        }
        if self.active_page == PageId::MultiViewport {
            let step = self.demo.multi_wipe.controller.borrow_mut().tick(dt);
            if step.changed || step.needs_tick {
                moving = true;
            }
        }
        if self.list_transitions.borrow_mut().step(dt) {
            moving = true;
        }
        let animated = match self.active_page {
            PageId::Assets | PageId::Sliders | PageId::Telemetry | PageId::Springs => true,
            PageId::Parity => self
                .demo
                .asset_hub
                .as_ref()
                .is_some_and(|hub| hub.inflight() > 0),
            _ => false,
        };
        self.animation_clock += dt;
        if animated && self.animation_clock >= 1.0 / 30.0 {
            self.animation_clock = 0.0;
            moving = true;
        }
        if moving {
            self.bump();
        }
        moving
    }

    pub fn push_history(&mut self, label: &'static str) {
        self.demo.history.truncate(self.demo.history_index);
        self.demo.history.push(label);
        self.demo.history_index = self.demo.history.len();
        let now = f64::from(self.demo.elapsed);
        let idx = self.demo.history_index as u32;
        self.demo
            .undo_stack
            .begin(TransactionKind::Discrete, label, now);
        self.demo.undo_stack.record_geometry(
            0,
            unbound_math::Rect::new((idx.saturating_sub(1) as f32) * 30.0, 0.0, 124.0, 60.0),
            unbound_math::Rect::new((idx as f32) * 30.0, 0.0, 124.0, 60.0),
            now,
        );
        self.demo.undo_stack.commit();
        self.bump();
    }

    pub fn undo(&mut self) {
        if self.demo.history_index > 0 {
            self.demo.history_index -= 1;
            let _ = self.demo.undo_stack.undo();
            self.bump();
        }
    }

    pub fn redo(&mut self) {
        if self.demo.history_index < self.demo.history.len() {
            self.demo.history_index += 1;
            let _ = self.demo.undo_stack.redo();
            self.bump();
        }
    }

    #[must_use]
    pub fn search_results(&self) -> Vec<PageId> {
        let query = self.search.text().trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        PageId::ALL
            .iter()
            .copied()
            .filter(|page| page.matches(&query))
            .take(4)
            .collect()
    }

    pub fn record_search_history_target(&mut self, query_to_record: &str, hit: SearchHit) {
        let trimmed = query_to_record.trim();
        if trimmed.is_empty() {
            return;
        }
        self.search_history_targets
            .insert(format!("history:{trimmed}"), hit);
    }

    #[must_use]
    pub fn resolve_search_target(&self, item_id: &str) -> Option<SearchHit> {
        if let Some(hit) = parse_search_item_id(item_id) {
            return Some(hit);
        }
        if let Some(&hit) = self.search_history_targets.get(item_id) {
            return Some(hit);
        }
        let entry = self
            .search
            .inner
            .history
            .iter()
            .find(|entry| entry.id == item_id)?;
        for page in PageId::ALL {
            if page.localized_info(self.locale).short == entry.title
                || page.info().short == entry.title
            {
                return Some(SearchHit::Page(page));
            }
        }
        for &id in WidgetCatalogId::ALL {
            if crate::pages::components::component_nav_label_localized(id, self.locale)
                == entry.title
                || crate::pages::components::component_nav_label(id) == entry.title
            {
                return Some(SearchHit::Component(id));
            }
        }
        None
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SearchHit {
    Page(PageId),
    Component(WidgetCatalogId),
}

#[must_use]
pub fn build_showcase_search_items(locale: Locale, component_prefix: &str) -> Vec<SearchItem> {
    let mut items = Vec::with_capacity(2 + PageId::ALL.len() + WidgetCatalogId::ALL.len());
    items.push(SearchItem::group_header("Pages"));
    for page in PageId::ALL {
        let info = page.localized_info(locale);
        let en_info = page.info();
        let zh_info = page.localized_info(Locale::ZhCn);
        let subtitle = format!(
            "{} · {}",
            page.category().localized_label(locale),
            info.crates.first().copied().unwrap_or("unbound")
        );
        let keywords = format!(
            "{} {} {} {} {} {} {}",
            en_info.short,
            en_info.title,
            en_info.keywords,
            zh_info.short,
            zh_info.title,
            page.zh_keywords(),
            info.crates.join(" ")
        );
        items.push(
            SearchItem::new(format!("page:{}", page.index()), info.short)
                .with_subtitle(subtitle)
                .with_keywords(keywords)
                .with_group("Pages")
                .with_leading_icon(FluentIcon::Layers),
        );
    }

    items.push(SearchItem::group_header("Components"));
    for &id in WidgetCatalogId::ALL {
        let title = crate::pages::components::component_nav_label_localized(id, locale);
        let en_title = crate::pages::components::component_nav_label(id);
        let mod_name = id.module_name();
        let kw = crate::pages::components::component_search_keywords(id);
        let subtitle = format!("{component_prefix} · {mod_name}");
        let keywords = format!("{en_title} {mod_name} {kw} component widget");
        items.push(
            SearchItem::new(format!("component:{}", id as usize), title)
                .with_subtitle(subtitle)
                .with_keywords(keywords)
                .with_group("Components")
                .with_leading_icon(FluentIcon::Grid),
        );
    }
    items
}

#[must_use]
pub fn parse_search_item_id(id: &str) -> Option<SearchHit> {
    if let Some(rest) = id.strip_prefix("page:") {
        let idx = rest.parse::<usize>().ok()?;
        if idx < PageId::ALL.len() {
            return Some(SearchHit::Page(PageId::from_index(idx)));
        }
    } else if let Some(rest) = id.strip_prefix("component:") {
        let idx = rest.parse::<usize>().ok()?;
        return WidgetCatalogId::ALL
            .get(idx)
            .copied()
            .map(SearchHit::Component);
    }
    None
}

#[derive(Clone, Debug)]
pub struct ComponentSandboxState {
    pub click_counts: HashMap<u8, u32>,
    pub toggles: HashMap<u8, bool>,
    pub selected_indices: HashMap<u8, usize>,
    pub text_buffers: HashMap<u8, String>,
    pub text_edits: HashMap<u8, unbound_widgets::text_input::TextEditState>,
    pub active_text_widget: Option<WidgetCatalogId>,
    pub tag_input: unbound_widgets::tag_input::TagInputState,
    pub tag_input_stage_rect: Cell<Option<Rect>>,
    pub hotkey_text: String,
    pub slider_values: HashMap<u8, f32>,
    pub calendar_view: CalendarState,
    pub date_range_picker: CalendarState,
    pub calendar_date_picker: unbound_widgets::calendar_date_picker::CalendarDatePickerState,
    pub calendar_stage_rect: Cell<Option<Rect>>,
    pub date_range_stage_rect: Cell<Option<Rect>>,
    pub calendar_date_picker_stage_rect: Cell<Option<Rect>>,
    pub stage_rects: RefCell<HashMap<u8, Rect>>,
    pub tab_view_tabs: Vec<String>,
    pub tab_view_next_id: usize,
    pub tab_hover_preview: RefCell<unbound_widgets::HoverPreviewSession>,
    pub tab_hover_preview_targets: RefCell<Vec<unbound_widgets::HoverPreviewTarget>>,
    pub tab_hover_preview_card_node: Cell<Option<u64>>,
    pub tab_hover_preview_enabled: Cell<bool>,
    pub tab_hover_preview_capture_target: Cell<Option<unbound_app::ActivePreviewCaptureTarget>>,
    pub tab_hover_preview_hovered_key: Cell<Option<unbound_app::SnapshotCacheKey>>,
    pub tab_hover_preview_media: Cell<unbound_widgets::TabPreviewMedia>,
    pub nav_demo_pane_open: bool,
    pub address_bar_depth: usize,
    pub address_bar_segments: Vec<String>,
    pub address_bar_history: Vec<Vec<String>>,
    pub address_bar_history_pos: usize,
    pub address_bar_editing: bool,
    pub address_bar_refresh_count: u32,
    pub rating_value: f32,
    pub pips_page: usize,
    pub pending_standalone_demo: Option<StandaloneDemoKind>,
    pub dock_active_tab: usize,
    pub dock_split_right: bool,
    pub dock_preview_zone: usize,
    pub app_window_theme_idx: usize,
    pub app_window_caption_state: u8,
    pub app_window_nav_idx: usize,
    pub split_pane_ratio: f32,
    pub multi_split_preset: usize,
    pub multi_split_weights: Vec<f32>,
    pub title_bar_last_action: &'static str,
    pub title_bar_maximized: bool,
    pub alert_dialog_open: bool,
    pub alert_dialog_result: &'static str,
    pub popconfirm_open: bool,
    pub popconfirm_result: &'static str,
    pub toast_visible: bool,
    pub toast_count: u32,
    pub toast_last_action: &'static str,
    pub terminal_view_state: RefCell<unbound_widgets::TerminalViewState>,
}

pub const COMPONENT_PART_LAUNCH_DEMO_BASE: u16 = 900;

impl Default for ComponentSandboxState {
    fn default() -> Self {
        let today = NaiveDate::new(2026, 11, 24).expect("valid showcase date");
        let mut calendar_view = CalendarState::new(today, CalendarSelectionMode::Single);
        calendar_view.select(today);

        let mut date_range_picker = CalendarState::new(today, CalendarSelectionMode::Range);
        if let Some(start) = NaiveDate::new(2026, 11, 10) {
            date_range_picker.select(start);
        }
        if let Some(end) = NaiveDate::new(2026, 11, 18) {
            date_range_picker.select(end);
        }
        if let Some(blk) = NaiveDate::new(2026, 11, 20) {
            date_range_picker.blackout_dates.push(blk);
        }

        let calendar_date_picker =
            unbound_widgets::calendar_date_picker::CalendarDatePickerState::with_date(today);

        let mut tag_input = unbound_widgets::tag_input::TagInputState::new();
        let tag_desc = unbound_widgets::tag_input::TagInputDesc::new(Rect::ZERO);
        for t in ["rust", "vulkan", "wgpu", "fluent"] {
            let _ = tag_input.insert_tag(t, &tag_desc);
        }

        let initial_segments = vec![
            "Workspace".to_owned(),
            "Assets".to_owned(),
            "Shaders".to_owned(),
            "PBR".to_owned(),
        ];

        Self {
            click_counts: HashMap::new(),
            toggles: HashMap::new(),
            selected_indices: HashMap::new(),
            text_buffers: HashMap::new(),
            text_edits: HashMap::new(),
            active_text_widget: None,
            tag_input,
            tag_input_stage_rect: Cell::new(None),
            hotkey_text: "Ctrl+Shift+P".to_owned(),
            slider_values: HashMap::new(),
            calendar_view,
            date_range_picker,
            calendar_date_picker,
            calendar_stage_rect: Cell::new(None),
            date_range_stage_rect: Cell::new(None),
            calendar_date_picker_stage_rect: Cell::new(None),
            stage_rects: RefCell::new(HashMap::new()),
            tab_view_tabs: vec!["One".to_owned(), "Two".to_owned(), "Three".to_owned()],
            tab_view_next_id: 4,
            tab_hover_preview: RefCell::new(unbound_widgets::HoverPreviewSession::new()),
            tab_hover_preview_targets: RefCell::new(Vec::new()),
            tab_hover_preview_card_node: Cell::new(None),
            tab_hover_preview_enabled: Cell::new(true),
            tab_hover_preview_capture_target: Cell::new(None),
            tab_hover_preview_hovered_key: Cell::new(None),
            tab_hover_preview_media: Cell::new(unbound_widgets::TabPreviewMedia::MetadataFallback),
            nav_demo_pane_open: true,
            address_bar_depth: initial_segments.len(),
            address_bar_history: vec![initial_segments.clone()],
            address_bar_segments: initial_segments,
            address_bar_history_pos: 0,
            address_bar_editing: false,
            address_bar_refresh_count: 0,
            rating_value: 4.5,
            pips_page: 1,
            pending_standalone_demo: None,
            dock_active_tab: 0,
            dock_split_right: false,
            dock_preview_zone: 1,
            app_window_theme_idx: 0,
            app_window_caption_state: 0,
            app_window_nav_idx: 0,
            split_pane_ratio: 0.5,
            multi_split_preset: 0,
            multi_split_weights: vec![1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0],
            title_bar_last_action: "Ready",
            title_bar_maximized: false,
            alert_dialog_open: true,
            alert_dialog_result: "Awaiting action",
            popconfirm_open: true,
            popconfirm_result: "Awaiting action",
            toast_visible: true,
            toast_count: 1,
            toast_last_action: "Visible",
            terminal_view_state: RefCell::new(unbound_widgets::TerminalViewState::new()),
        }
    }
}

impl ComponentSandboxState {
    pub fn take_pending_standalone_demo(&mut self) -> Option<StandaloneDemoKind> {
        self.pending_standalone_demo.take()
    }

    #[must_use]
    pub fn multi_split_weights_for_count(&self, count: usize) -> Vec<f32> {
        let count = count.clamp(2, 4);
        if self.multi_split_weights.len() == count {
            return self.multi_split_weights.clone();
        }
        match (count, self.multi_split_preset % 4) {
            (2, 1) => vec![0.30, 0.70],
            (2, 2) => vec![0.65, 0.35],
            (2, 3) => vec![0.40, 0.60],
            (3, 1) => vec![0.20, 0.60, 0.20],
            (3, 2) => vec![0.55, 0.25, 0.20],
            (3, 3) => vec![0.20, 0.25, 0.55],
            (4, 1) => vec![0.15, 0.35, 0.35, 0.15],
            (4, 2) => vec![0.45, 0.20, 0.20, 0.15],
            (4, 3) => vec![0.15, 0.20, 0.20, 0.45],
            _ => vec![1.0 / count as f32; count],
        }
    }

    pub fn apply_multi_split_preset(&mut self, preset: usize) {
        self.multi_split_preset = preset % 4;
        self.multi_split_weights = match self.multi_split_preset {
            1 => vec![0.20, 0.60, 0.20],
            2 => vec![0.55, 0.25, 0.20],
            3 => vec![0.20, 0.25, 0.55],
            _ => vec![1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0],
        };
    }

    #[must_use]
    pub fn get_clicks(&self, id: WidgetCatalogId) -> u32 {
        self.click_counts.get(&(id as u8)).copied().unwrap_or(0)
    }

    #[must_use]
    pub fn get_toggle(&self, id: WidgetCatalogId) -> bool {
        self.toggles.get(&(id as u8)).copied().unwrap_or(false)
    }

    #[must_use]
    pub fn get_selected(&self, id: WidgetCatalogId) -> usize {
        self.selected_indices.get(&(id as u8)).copied().unwrap_or(0)
    }

    #[must_use]
    pub const fn default_text_for(id: WidgetCatalogId) -> &'static str {
        match id {
            WidgetCatalogId::TextBox => "Unbound UI",
            WidgetCatalogId::TextBoxMultiline => {
                "Line 1: Release notes
Line 2: Fluent 2 metrics
Line 3: Ready for input"
            }
            WidgetCatalogId::PasswordBox => "hunter2",
            WidgetCatalogId::AutoSuggestBox => "Button",
            WidgetCatalogId::ComboBoxEditable => "Segoe UI Variable",
            WidgetCatalogId::PinInput => "4829",
            WidgetCatalogId::NumberBox => "42.0",
            WidgetCatalogId::ExpressionNumberBox => "1280 / 2 + 64",
            WidgetCatalogId::RichEditBox => {
                "Fluent Design System
Type here to edit formatted notes."
            }
            WidgetCatalogId::RichSuggestBox => "Notify @alex about #release-v2",
            WidgetCatalogId::CodeEditor => {
                "fn greet(name: &str) -> String {\n    format!(\"Hello, {name}!\")\n}"
            }
            WidgetCatalogId::TerminalView => "cargo nextest run -p unbound-widgets",
            WidgetCatalogId::AddressBar => "Workspace/Assets/Shaders/PBR",
            _ => "",
        }
    }

    #[must_use]
    pub const fn is_multiline_widget(id: WidgetCatalogId) -> bool {
        matches!(
            id,
            WidgetCatalogId::TextBoxMultiline
                | WidgetCatalogId::CodeEditor
                | WidgetCatalogId::RichEditBox
                | WidgetCatalogId::TerminalView
        )
    }

    #[must_use]
    pub fn is_text_focused(&self, id: WidgetCatalogId) -> bool {
        self.active_text_widget == Some(id)
    }

    pub fn focus_text_widget(&mut self, id: WidgetCatalogId, default: &str) {
        self.active_text_widget = Some(id);
        if id != WidgetCatalogId::TagInput && id != WidgetCatalogId::HotkeyInput {
            let _ = self.text_edit_mut(id, default);
        }
    }

    pub fn blur_text_widget(&mut self) {
        if let Some(prev) = self.active_text_widget.take() {
            if prev == WidgetCatalogId::AddressBar {
                self.address_bar_editing = false;
            }
        }
    }

    #[must_use]
    pub fn text_edit(
        &self,
        id: WidgetCatalogId,
    ) -> Option<&unbound_widgets::text_input::TextEditState> {
        self.text_edits.get(&(id as u8))
    }

    pub fn text_edit_mut(
        &mut self,
        id: WidgetCatalogId,
        default: &str,
    ) -> &mut unbound_widgets::text_input::TextEditState {
        let key = id as u8;
        self.text_edits.entry(key).or_insert_with(|| {
            let init = self
                .text_buffers
                .get(&key)
                .map(String::as_str)
                .unwrap_or(default);
            let mut st = unbound_widgets::text_input::TextEditState::with_text(init);
            let end = st.text().len();
            st.set_cursor(end, false);
            st
        })
    }

    pub fn navigate_address_bar(&mut self, segments: Vec<String>) {
        if segments.is_empty() {
            return;
        }
        if self.address_bar_segments == segments {
            self.address_bar_depth = segments.len();
            return;
        }
        self.address_bar_history
            .truncate(self.address_bar_history_pos + 1);
        self.address_bar_history.push(segments.clone());
        self.address_bar_history_pos = self.address_bar_history.len() - 1;
        self.address_bar_depth = segments.len();
        self.address_bar_segments = segments;
        let joined = self.address_bar_segments.join("/");
        self.text_edits.insert(
            WidgetCatalogId::AddressBar as u8,
            unbound_widgets::text_input::TextEditState::with_text(&joined),
        );
    }

    #[must_use]
    pub fn get_text<'a>(&'a self, id: WidgetCatalogId, default: &'a str) -> &'a str {
        let key = id as u8;
        if let Some(edit) = self.text_edits.get(&key) {
            return edit.text();
        }
        self.text_buffers
            .get(&key)
            .map(String::as_str)
            .unwrap_or(default)
    }

    #[must_use]
    pub fn get_slider(&self, id: WidgetCatalogId, default: f32) -> f32 {
        self.slider_values
            .get(&(id as u8))
            .copied()
            .unwrap_or(default)
    }

    pub fn set_stage_rect(&self, id: WidgetCatalogId, rect: Rect) {
        self.stage_rects.borrow_mut().insert(id as u8, rect);
    }

    #[must_use]
    pub fn stage_rect(&self, id: WidgetCatalogId) -> Option<Rect> {
        self.stage_rects.borrow().get(&(id as u8)).copied()
    }

    pub fn set_calendar_blackouts_enabled(&mut self, enabled: bool) {
        self.calendar_view.blackout_dates.clear();
        if enabled {
            let ym = self.calendar_view.view();
            for day in [12u8, 19, 26] {
                if let Some(d) = NaiveDate::new(ym.year, ym.month, day) {
                    self.calendar_view.blackout_dates.push(d);
                }
            }
        }
    }
}

#[deny(unreachable_patterns)]
pub fn reduce_showcase_component(
    id: WidgetCatalogId,
    sandbox: &mut ComponentSandboxState,
    click_pos: Option<Vec2>,
    stage_rect: Option<Rect>,
    part: u16,
) -> bool {
    if (COMPONENT_PART_LAUNCH_DEMO_BASE..COMPONENT_PART_LAUNCH_DEMO_BASE + 16).contains(&part)
        && let Some(kind) =
            StandaloneDemoKind::from_index((part - COMPONENT_PART_LAUNCH_DEMO_BASE) as usize)
    {
        sandbox.pending_standalone_demo = Some(kind);
        return true;
    }
    let key = id as u8;
    let stage = stage_rect.or_else(|| sandbox.stage_rect(id));
    let sub_idx = (part >= 1000).then(|| (part - 1000) as usize);
    match id {
        WidgetCatalogId::Button
        | WidgetCatalogId::SplitButton
        | WidgetCatalogId::HyperlinkButton
        | WidgetCatalogId::RepeatButton
        | WidgetCatalogId::DropDownButton
        | WidgetCatalogId::AppBarButton => {
            let count = sandbox.click_counts.entry(key).or_insert(0);
            *count = count.wrapping_add(1);
            true
        }
        WidgetCatalogId::CheckBoxWithDescription | WidgetCatalogId::FlipSide => {
            let on = sandbox.toggles.entry(key).or_insert(false);
            *on = !*on;
            true
        }
        WidgetCatalogId::Segmented => {
            if let Some(idx) = sub_idx {
                sandbox.selected_indices.insert(key, idx % 3);
                true
            } else if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let rel = ((pos.x - rect.origin.x) / rect.size.x.max(1.0)).clamp(0.0, 0.999);
                sandbox
                    .selected_indices
                    .insert(key, (rel * 3.0).floor() as usize);
                true
            } else {
                false
            }
        }
        WidgetCatalogId::Dock => match part {
            10..=12 => {
                sandbox.dock_active_tab = (part - 10) as usize;
                true
            }
            30..=33 => {
                sandbox.dock_preview_zone = (part - 30) as usize;
                true
            }
            34 => {
                sandbox.dock_split_right = !sandbox.dock_split_right;
                true
            }
            _ => {
                if let (Some(pos), Some(rect)) = (click_pos, stage) {
                    if pos.y <= rect.origin.y + 42.0 {
                        let rel =
                            ((pos.x - rect.origin.x) / rect.size.x.max(1.0)).clamp(0.0, 0.999);
                        sandbox.dock_active_tab = (rel * 3.0).floor() as usize;
                    } else {
                        sandbox.dock_preview_zone = (sandbox.dock_preview_zone + 1) % 4;
                    }
                } else {
                    sandbox.dock_active_tab = (sandbox.dock_active_tab + 1) % 3;
                }
                true
            }
        },
        WidgetCatalogId::AppWindow => match part {
            40..=42 => {
                sandbox.app_window_nav_idx = (part - 40) as usize;
                true
            }
            43 => {
                sandbox.app_window_theme_idx = (sandbox.app_window_theme_idx + 1) % 3;
                true
            }
            44 => {
                sandbox.app_window_caption_state = 1;
                true
            }
            45 => {
                sandbox.app_window_caption_state = if sandbox.app_window_caption_state == 2 {
                    0
                } else {
                    2
                };
                true
            }
            46 => {
                sandbox.app_window_caption_state = 3;
                true
            }
            _ => {
                sandbox.app_window_theme_idx = (sandbox.app_window_theme_idx + 1) % 3;
                true
            }
        },
        WidgetCatalogId::SplitPane => match part {
            50 => {
                sandbox.split_pane_ratio = 0.30;
                true
            }
            51 => {
                sandbox.split_pane_ratio = 0.50;
                true
            }
            52 => {
                sandbox.split_pane_ratio = 0.70;
                true
            }
            _ => {
                if let (Some(pos), Some(rect)) = (click_pos, stage) {
                    let t = ((pos.x - rect.origin.x) / rect.size.x.max(1.0)).clamp(0.15, 0.85);
                    sandbox.split_pane_ratio = (t * 20.0).round() / 20.0;
                } else {
                    sandbox.split_pane_ratio = if sandbox.split_pane_ratio < 0.40 {
                        0.50
                    } else if sandbox.split_pane_ratio < 0.60 {
                        0.70
                    } else {
                        0.30
                    };
                }
                true
            }
        },
        WidgetCatalogId::MultiSplit => match part {
            60..=63 => {
                sandbox.apply_multi_split_preset((part - 60) as usize);
                true
            }
            _ => {
                let next = (sandbox.multi_split_preset + 1) % 4;
                sandbox.apply_multi_split_preset(next);
                true
            }
        },
        WidgetCatalogId::TitleBar => match part {
            70 => {
                sandbox.title_bar_last_action = "Drag Region";
                true
            }
            71 => {
                sandbox.title_bar_last_action = "Minimized";
                true
            }
            72 => {
                sandbox.title_bar_maximized = !sandbox.title_bar_maximized;
                sandbox.title_bar_last_action = if sandbox.title_bar_maximized {
                    "Maximized"
                } else {
                    "Restored"
                };
                true
            }
            73 => {
                sandbox.title_bar_last_action = "Close Clicked";
                true
            }
            _ => {
                if let (Some(pos), Some(rect)) = (click_pos, stage) {
                    let right_dist = rect.max().x - pos.x;
                    if right_dist <= 46.0 {
                        sandbox.title_bar_last_action = "Close Clicked";
                    } else if right_dist <= 92.0 {
                        sandbox.title_bar_maximized = !sandbox.title_bar_maximized;
                        sandbox.title_bar_last_action = if sandbox.title_bar_maximized {
                            "Maximized"
                        } else {
                            "Restored"
                        };
                    } else if right_dist <= 138.0 {
                        sandbox.title_bar_last_action = "Minimized";
                    } else {
                        sandbox.title_bar_last_action = "Drag Region";
                    }
                } else {
                    sandbox.title_bar_maximized = !sandbox.title_bar_maximized;
                    sandbox.title_bar_last_action = if sandbox.title_bar_maximized {
                        "Maximized"
                    } else {
                        "Restored"
                    };
                }
                true
            }
        },
        WidgetCatalogId::AlertDialog => match part {
            80 => {
                sandbox.alert_dialog_open = true;
                sandbox.alert_dialog_result = "Awaiting action";
                true
            }
            81 => {
                sandbox.alert_dialog_open = false;
                sandbox.alert_dialog_result = "Cancelled";
                true
            }
            82 => {
                sandbox.alert_dialog_open = false;
                sandbox.alert_dialog_result = "Confirmed";
                true
            }
            _ => {
                if !sandbox.alert_dialog_open {
                    sandbox.alert_dialog_open = true;
                    sandbox.alert_dialog_result = "Awaiting action";
                } else if let (Some(pos), Some(rect)) = (click_pos, stage) {
                    if pos.x >= rect.center().x {
                        sandbox.alert_dialog_open = false;
                        sandbox.alert_dialog_result = "Confirmed";
                    } else {
                        sandbox.alert_dialog_open = false;
                        sandbox.alert_dialog_result = "Cancelled";
                    }
                } else {
                    sandbox.alert_dialog_open = false;
                    sandbox.alert_dialog_result = "Confirmed";
                }
                true
            }
        },
        WidgetCatalogId::Popconfirm => match part {
            83 => {
                sandbox.popconfirm_open = !sandbox.popconfirm_open;
                if sandbox.popconfirm_open {
                    sandbox.popconfirm_result = "Awaiting action";
                }
                true
            }
            84 => {
                sandbox.popconfirm_open = false;
                sandbox.popconfirm_result = "Cancelled";
                true
            }
            85 => {
                sandbox.popconfirm_open = false;
                sandbox.popconfirm_result = "Confirmed";
                true
            }
            _ => {
                if !sandbox.popconfirm_open {
                    sandbox.popconfirm_open = true;
                    sandbox.popconfirm_result = "Awaiting action";
                } else if let (Some(pos), Some(rect)) = (click_pos, stage) {
                    if pos.x >= rect.center().x {
                        sandbox.popconfirm_open = false;
                        sandbox.popconfirm_result = "Confirmed";
                    } else {
                        sandbox.popconfirm_open = false;
                        sandbox.popconfirm_result = "Cancelled";
                    }
                } else {
                    sandbox.popconfirm_open = false;
                    sandbox.popconfirm_result = "Confirmed";
                }
                true
            }
        },
        WidgetCatalogId::Toast => match part {
            86 => {
                sandbox.toast_visible = true;
                sandbox.toast_count = sandbox.toast_count.saturating_add(1);
                sandbox.toast_last_action = "Triggered";
                true
            }
            87 => {
                sandbox.toast_visible = true;
                sandbox.toast_last_action = "Action Confirmed";
                true
            }
            88 => {
                sandbox.toast_visible = false;
                sandbox.toast_last_action = "Dismissed";
                true
            }
            _ => {
                if !sandbox.toast_visible {
                    sandbox.toast_visible = true;
                    sandbox.toast_count = sandbox.toast_count.saturating_add(1);
                    sandbox.toast_last_action = "Triggered";
                } else if let (Some(pos), Some(rect)) = (click_pos, stage) {
                    if pos.x >= rect.max().x - 64.0 {
                        sandbox.toast_visible = false;
                        sandbox.toast_last_action = "Dismissed";
                    } else {
                        sandbox.toast_last_action = "Action Confirmed";
                    }
                } else {
                    sandbox.toast_last_action = "Action Confirmed";
                }
                true
            }
        },
        WidgetCatalogId::NodeGraph => {
            let next = match part {
                10 => 1,
                11 => 2,
                12 => {
                    let on = sandbox.toggles.entry(key).or_insert(false);
                    *on = !*on;
                    return true;
                }
                _ => (sandbox.get_selected(id) + 1) % 4,
            };
            sandbox.selected_indices.insert(key, next);
            sandbox.toggles.insert(key, next >= 2);
            true
        }
        WidgetCatalogId::Minimap => {
            let next = (sandbox.get_selected(id) + 1) % 5;
            sandbox.selected_indices.insert(key, next);
            true
        }
        WidgetCatalogId::Gizmo => {
            let next = (sandbox.get_selected(id) + 1) % 3;
            sandbox.selected_indices.insert(key, next);
            true
        }
        WidgetCatalogId::InkCanvas => {
            let next = (sandbox.get_selected(id) + 1) % 3;
            sandbox.selected_indices.insert(key, next);
            let strokes = sandbox.click_counts.entry(key).or_insert(0);
            *strokes = if next == 2 { 0 } else { (*strokes + 1).min(6) };
            true
        }
        WidgetCatalogId::MapControl => {
            let next = (sandbox.get_selected(id) + 1) % 4;
            sandbox.selected_indices.insert(key, next);
            let zoom_tier = sandbox.click_counts.entry(key).or_insert(0);
            *zoom_tier = (*zoom_tier + 1) % 4;
            true
        }
        WidgetCatalogId::MediaTransportControls => {
            if part == 11 {
                let muted = (sandbox.get_selected(id) + 1) % 2;
                sandbox.selected_indices.insert(key, muted);
                return true;
            }
            let playing = sandbox.toggles.entry(key).or_insert(false);
            *playing = !*playing;
            let cur_pos = sandbox.slider_values.get(&key).copied().unwrap_or(35.0);
            let next_pos = (cur_pos + 15.0) % 100.0;
            sandbox.slider_values.insert(key, next_pos);
            if let (Some(pos), Some(rect)) = (click_pos, stage)
                && pos.x >= rect.origin.x + rect.size.x * 0.72
            {
                let muted = (sandbox.get_selected(id) + 1) % 2;
                sandbox.selected_indices.insert(key, muted);
            }
            true
        }
        WidgetCatalogId::MediaPlayerElement => {
            let playing = sandbox.toggles.entry(key).or_insert(false);
            *playing = !*playing;
            if *playing {
                let cur_pos = sandbox.slider_values.get(&key).copied().unwrap_or(28.0);
                sandbox.slider_values.insert(key, (cur_pos + 12.0) % 100.0);
            }
            true
        }
        WidgetCatalogId::ScrollViewer => {
            let next = (sandbox.get_selected(id) + 1) % 3;
            sandbox.selected_indices.insert(key, next);
            let pct = match next {
                1 => 50.0,
                2 => 100.0,
                _ => 0.0,
            };
            sandbox.slider_values.insert(key, pct);
            true
        }
        WidgetCatalogId::AnnotatedScrollBar => {
            let next = if (10..15).contains(&part) {
                (part - 10) as usize
            } else {
                (sandbox.get_selected(id) + 1) % 5
            };
            sandbox.selected_indices.insert(key, next);
            sandbox.slider_values.insert(key, next as f32 * 25.0);
            true
        }
        WidgetCatalogId::CommandPalette => {
            if part == 20 {
                let open = sandbox.toggles.entry(key).or_insert(true);
                *open = !*open;
                return true;
            }
            let next = if (10..18).contains(&part) {
                (part - 10) as usize
            } else {
                (sandbox.get_selected(id) + 1) % 8
            };
            sandbox.selected_indices.insert(key, next);
            sandbox.toggles.insert(key, true);
            let count = sandbox.click_counts.entry(key).or_insert(0);
            *count = count.wrapping_add(1);
            true
        }
        WidgetCatalogId::CommandBarFlyout => {
            if part == 20 {
                let expanded = sandbox.toggles.entry(key).or_insert(false);
                *expanded = !*expanded;
                return true;
            }
            let next = if (10..15).contains(&part) {
                (part - 10) as usize
            } else {
                let idx = (sandbox.get_selected(id) + 1) % 5;
                if idx == 0 {
                    let expanded = sandbox.toggles.entry(key).or_insert(false);
                    *expanded = !*expanded;
                }
                idx
            };
            sandbox.selected_indices.insert(key, next);
            let count = sandbox.click_counts.entry(key).or_insert(0);
            *count = count.wrapping_add(1);
            true
        }
        WidgetCatalogId::SplitMenuFlyoutItem => match part {
            10 => {
                let count = sandbox.click_counts.entry(key).or_insert(0);
                *count = count.wrapping_add(1);
                sandbox.selected_indices.insert(key, 1);
                true
            }
            11 => {
                let open = sandbox.toggles.entry(key).or_insert(false);
                *open = !*open;
                true
            }
            _ => {
                let hit_trigger = match (click_pos, stage) {
                    (Some(pos), Some(rect)) => {
                        let item_w = rect.size.x.min(280.0);
                        pos.x >= rect.origin.x + 8.0 + item_w - 36.0
                    }
                    _ => false,
                };
                if hit_trigger {
                    let open = sandbox.toggles.entry(key).or_insert(false);
                    *open = !*open;
                } else {
                    let count = sandbox.click_counts.entry(key).or_insert(0);
                    *count = count.wrapping_add(1);
                    sandbox.selected_indices.insert(key, 1);
                }
                true
            }
        },
        WidgetCatalogId::TabbedCommandBar => {
            let next = if (10..13).contains(&part) {
                (part - 10) as usize
            } else if let (Some(pos), Some(rect)) = (click_pos, stage) {
                if pos.y <= rect.origin.y + 40.0 {
                    let tab_w = (rect.size.x.min(420.0) / 3.0).max(1.0);
                    (((pos.x - rect.origin.x) / tab_w).floor().clamp(0.0, 2.0)) as usize
                } else {
                    (sandbox.get_selected(id) + 1) % 3
                }
            } else {
                (sandbox.get_selected(id) + 1) % 3
            };
            sandbox.selected_indices.insert(key, next);
            true
        }
        WidgetCatalogId::StepBarWizard => {
            let next = if (10..14).contains(&part) {
                (part - 10) as usize
            } else {
                (sandbox.get_selected(id) + 1) % 4
            };
            sandbox.selected_indices.insert(key, next);
            true
        }
        WidgetCatalogId::Tour => {
            let cur = sandbox.get_selected(id) % 3;
            let next = match part {
                10 => 0,
                11 => cur.saturating_sub(1),
                _ => (cur + 1) % 3,
            };
            sandbox.selected_indices.insert(key, next);
            true
        }
        WidgetCatalogId::ExcelColumnFilterTable => match part {
            10 => {
                let next = (sandbox.get_selected(id) + 1) % 3;
                sandbox.selected_indices.insert(key, next);
                true
            }
            11 => {
                let active_only = sandbox.toggles.entry(key).or_insert(false);
                *active_only = !*active_only;
                true
            }
            _ => {
                let hit_status_col = match (click_pos, stage) {
                    (Some(pos), Some(rect)) => {
                        pos.x >= rect.origin.x + rect.size.x.min(560.0) * 0.65
                    }
                    _ => false,
                };
                if hit_status_col {
                    let active_only = sandbox.toggles.entry(key).or_insert(false);
                    *active_only = !*active_only;
                } else {
                    let next = (sandbox.get_selected(id) + 1) % 3;
                    sandbox.selected_indices.insert(key, next);
                }
                true
            }
        },
        WidgetCatalogId::PropertyGrid => {
            let next = if (10..14).contains(&part) {
                (part - 10) as usize
            } else {
                (sandbox.get_selected(id) + 1) % 4
            };
            sandbox.selected_indices.insert(key, next);
            if next == 3 || part == 13 {
                let flipped = sandbox.toggles.entry(key).or_insert(false);
                *flipped = !*flipped;
            }
            true
        }
        WidgetCatalogId::ColorPickerButton => {
            if (10..14).contains(&part) {
                sandbox.selected_indices.insert(key, (part - 10) as usize);
                sandbox.toggles.insert(key, false);
                return true;
            }
            let next = (sandbox.get_selected(id) + 1) % 4;
            sandbox.selected_indices.insert(key, next);
            let open = sandbox.toggles.entry(key).or_insert(false);
            *open = !*open;
            true
        }
        WidgetCatalogId::Eyedropper => {
            let next = (sandbox.get_selected(id) + 1) % 4;
            sandbox.selected_indices.insert(key, next);
            true
        }
        WidgetCatalogId::Descriptions
        | WidgetCatalogId::InfoBar
        | WidgetCatalogId::InfoBadge
        | WidgetCatalogId::Chip
        | WidgetCatalogId::FontIcon
        | WidgetCatalogId::PersonPicture
        | WidgetCatalogId::AvatarGroup
        | WidgetCatalogId::Containers
        | WidgetCatalogId::EmptyState
        | WidgetCatalogId::Watermark
        | WidgetCatalogId::NinePatch
        | WidgetCatalogId::StackPanel
        | WidgetCatalogId::Wrap
        | WidgetCatalogId::Grid
        | WidgetCatalogId::Canvas
        | WidgetCatalogId::RelativePanel
        | WidgetCatalogId::VariableSizedWrapGrid
        | WidgetCatalogId::Viewbox
        | WidgetCatalogId::ContentPresenter
        | WidgetCatalogId::TwoPaneView
        | WidgetCatalogId::Divider
        | WidgetCatalogId::Form
        | WidgetCatalogId::StatusBar
        | WidgetCatalogId::Banner
        | WidgetCatalogId::FileDrop
        | WidgetCatalogId::RichTextBlock
        | WidgetCatalogId::RichTextLine
        | WidgetCatalogId::Overlay
        | WidgetCatalogId::Image
        | WidgetCatalogId::ShortcutBar
        | WidgetCatalogId::ShortcutManager
        | WidgetCatalogId::AppBarSeparator
        | WidgetCatalogId::AppBarElementContainer
        | WidgetCatalogId::TextBlock
        | WidgetCatalogId::RichTextBlockOverflow
        | WidgetCatalogId::SymbolIcon
        | WidgetCatalogId::BitmapIcon
        | WidgetCatalogId::PathIcon
        | WidgetCatalogId::ImageIcon
        | WidgetCatalogId::ItemsControl
        | WidgetCatalogId::ItemsRepeater
        | WidgetCatalogId::SemanticZoom
        | WidgetCatalogId::ScrollPresenter
        | WidgetCatalogId::Frame
        | WidgetCatalogId::AnimatedIcon
        | WidgetCatalogId::AnimatedVisualPlayer
        | WidgetCatalogId::ParallaxView
        | WidgetCatalogId::WebView2
        | WidgetCatalogId::CaptureElement
        | WidgetCatalogId::SwapChainPanel
        | WidgetCatalogId::LottieVisualSource
        | WidgetCatalogId::InkPresenter
        | WidgetCatalogId::TableViewWasdk
        | WidgetCatalogId::ChartWasdk
        | WidgetCatalogId::MarkdownTextBlock
        | WidgetCatalogId::UniformGrid
        | WidgetCatalogId::ConstrainedBox
        | WidgetCatalogId::DockPanel
        | WidgetCatalogId::SwitchPresenter
        | WidgetCatalogId::HeaderedItemsControl
        | WidgetCatalogId::HeaderedTreeView
        | WidgetCatalogId::PropertySizer
        | WidgetCatalogId::ContentSizer
        | WidgetCatalogId::WrapLayout
        | WidgetCatalogId::StaggeredLayout
        | WidgetCatalogId::LayoutTransformControl
        | WidgetCatalogId::MetadataControl
        | WidgetCatalogId::DataTablePanel
        | WidgetCatalogId::CanvasLayout
        | WidgetCatalogId::StackedNotificationsBehavior
        | WidgetCatalogId::AttachedShadow
        | WidgetCatalogId::PipelineVisual
        | WidgetCatalogId::RadialGradientBrush
        | WidgetCatalogId::TransitionHelper
        | WidgetCatalogId::CameraPreview
        | WidgetCatalogId::RivePlayer
        | WidgetCatalogId::MarqueeText
        | WidgetCatalogId::AdaptiveGridView
        | WidgetCatalogId::DropShadowPanel
        | WidgetCatalogId::HeaderedTextBlock
        | WidgetCatalogId::OpacityMaskView
        | WidgetCatalogId::DockLayout
        | WidgetCatalogId::UniformGridLayout
        | WidgetCatalogId::CanvasView
        | WidgetCatalogId::TokenView
        | WidgetCatalogId::ImageEx
        | WidgetCatalogId::TileControl
        | WidgetCatalogId::Shield
        | WidgetCatalogId::AnalogClock
        | WidgetCatalogId::Magnifier
        | WidgetCatalogId::SplashScreen
        | WidgetCatalogId::LiveChartsSuite
        | WidgetCatalogId::ShortcutKeyVisual
        | WidgetCatalogId::ShortcutHint
        | WidgetCatalogId::CornerPreview
        | WidgetCatalogId::CopyButton
        | WidgetCatalogId::WizardSteps
        | WidgetCatalogId::TransferStage
        | WidgetCatalogId::ColorSwatch
        | WidgetCatalogId::Skeleton
        | WidgetCatalogId::CodeBlock => false,
        WidgetCatalogId::CheckBox
        | WidgetCatalogId::ToggleSwitch
        | WidgetCatalogId::ToggleButton
        | WidgetCatalogId::ToggleSplitButton
        | WidgetCatalogId::Expander
        | WidgetCatalogId::PanelStack
        | WidgetCatalogId::SettingsCard
        | WidgetCatalogId::SettingsExpander
        | WidgetCatalogId::ContentDialog
        | WidgetCatalogId::SplitView
        | WidgetCatalogId::Flyout
        | WidgetCatalogId::ToolTip
        | WidgetCatalogId::HoverCard
        | WidgetCatalogId::LoadingOverlay
        | WidgetCatalogId::QueryBuilder
        | WidgetCatalogId::SchemaForm
        | WidgetCatalogId::AppBarToggleButton
        | WidgetCatalogId::TeachingTip
        | WidgetCatalogId::HeaderedContentControl => {
            let on = sandbox.toggles.entry(key).or_insert(false);
            *on = !*on;
            true
        }
        WidgetCatalogId::Pivot => {
            let labels = ["Overview", "Activity", "Settings"];
            let target = if (10..13).contains(&part) {
                Some((part - 10) as usize)
            } else if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let desc = unbound_widgets::pivot::PivotDesc::new(
                    Rect::new(
                        rect.origin.x,
                        rect.origin.y,
                        rect.size.x.min(360.0),
                        unbound_widgets::pivot::PIVOT_HEIGHT,
                    ),
                    &labels,
                )
                .with_item_widths(&[104.0, 96.0, 88.0]);
                (0..labels.len()).find(|&idx| desc.item_rect(idx).contains_point(pos))
            } else {
                sub_idx.map(|i| i % labels.len())
            };
            if let Some(idx) = target {
                sandbox.selected_indices.insert(key, idx);
                true
            } else {
                false
            }
        }
        WidgetCatalogId::SelectorBar => {
            let target = if (10..13).contains(&part) {
                Some((part - 10) as usize)
            } else if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let ctrl_rect = Rect::new(
                    rect.origin.x,
                    rect.origin.y,
                    rect.size.x.min(320.0),
                    rect.size.y.min(36.0),
                );
                let desc = unbound_widgets::segmented::SegmentedDesc::new(
                    ctrl_rect,
                    &["One", "Two", "Three"],
                );
                (0..3)
                    .find(|&idx| desc.segment_rect(idx).contains_point(pos))
                    .or_else(|| {
                        ctrl_rect.contains_point(pos).then(|| {
                            let rel = (pos.x - ctrl_rect.origin.x) / ctrl_rect.size.x.max(1.0);
                            (rel * 3.0).floor().clamp(0.0, 2.0) as usize
                        })
                    })
            } else {
                sub_idx.map(|i| i % 3)
            };
            if let Some(idx) = target {
                sandbox.selected_indices.insert(key, idx);
                true
            } else {
                false
            }
        }
        WidgetCatalogId::TabView => {
            let close_idx = if (100..200).contains(&part) {
                Some((part - 100) as usize)
            } else if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let titles: Vec<&str> = sandbox.tab_view_tabs.iter().map(String::as_str).collect();
                let desc = unbound_widgets::tabs::TabsDesc::new(
                    Rect::new(
                        rect.origin.x,
                        rect.origin.y,
                        rect.size.x,
                        rect.size.y.min(36.0),
                    ),
                    &titles,
                )
                .with_addable(true);
                desc.hit_test_close(0.0, pos)
            } else {
                None
            };
            if let Some(idx) = close_idx {
                if idx < sandbox.tab_view_tabs.len() {
                    if sandbox.tab_view_tabs.len() > 1 {
                        sandbox.tab_view_tabs.remove(idx);
                        let cur = sandbox.selected_indices.get(&key).copied().unwrap_or(0);
                        let next = if cur >= sandbox.tab_view_tabs.len() {
                            sandbox.tab_view_tabs.len() - 1
                        } else if idx < cur {
                            cur.saturating_sub(1)
                        } else {
                            cur
                        };
                        sandbox.selected_indices.insert(key, next);
                    } else {
                        sandbox.tab_view_tabs =
                            vec!["One".to_owned(), "Two".to_owned(), "Three".to_owned()];
                        sandbox.selected_indices.insert(key, 0);
                    }
                    return true;
                }
            }

            let add_clicked = part == 200
                || match (click_pos, stage) {
                    (Some(pos), Some(rect)) => {
                        let titles: Vec<&str> =
                            sandbox.tab_view_tabs.iter().map(String::as_str).collect();
                        let desc = unbound_widgets::tabs::TabsDesc::new(
                            Rect::new(
                                rect.origin.x,
                                rect.origin.y,
                                rect.size.x,
                                rect.size.y.min(36.0),
                            ),
                            &titles,
                        )
                        .with_addable(true);
                        desc.hit_test_add(0.0, pos)
                    }
                    _ => false,
                };
            if add_clicked {
                if sandbox.tab_view_tabs.len() < 6 {
                    let label = format!("Tab {}", sandbox.tab_view_next_id);
                    sandbox.tab_view_next_id += 1;
                    sandbox.tab_view_tabs.push(label);
                    sandbox
                        .selected_indices
                        .insert(key, sandbox.tab_view_tabs.len() - 1);
                    return true;
                }
                return false;
            }

            let tab_idx = if (10..100).contains(&part) {
                Some((part - 10) as usize)
            } else if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let titles: Vec<&str> = sandbox.tab_view_tabs.iter().map(String::as_str).collect();
                let desc = unbound_widgets::tabs::TabsDesc::new(
                    Rect::new(
                        rect.origin.x,
                        rect.origin.y,
                        rect.size.x,
                        rect.size.y.min(36.0),
                    ),
                    &titles,
                )
                .with_addable(true);
                desc.hit_test_tab(0.0, pos)
            } else {
                sub_idx.map(|i| i % sandbox.tab_view_tabs.len().max(1))
            };
            if let Some(idx) = tab_idx {
                if idx < sandbox.tab_view_tabs.len() {
                    sandbox.selected_indices.insert(key, idx);
                    return true;
                }
            }
            false
        }
        WidgetCatalogId::NavigationView => {
            if part == 200 {
                sandbox.nav_demo_pane_open = !sandbox.nav_demo_pane_open;
                return true;
            }
            if (10..14).contains(&part) {
                sandbox.selected_indices.insert(key, (part - 10) as usize);
                return true;
            }
            if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let desc = unbound_widgets::navigation_view::NavigationViewDesc::new(
                    rect,
                    vec![
                        unbound_widgets::navigation_view::NavigationViewMenuItem::header(
                            "Workspace",
                        ),
                        unbound_widgets::navigation_view::NavigationViewMenuItem::item(
                            unbound_widgets::navigation_view::NavigationViewItem::new(1, "Home")
                                .with_icon(FluentIcon::Grid),
                        ),
                        unbound_widgets::navigation_view::NavigationViewMenuItem::item(
                            unbound_widgets::navigation_view::NavigationViewItem::new(
                                2, "Sessions",
                            )
                            .with_icon(FluentIcon::Bolt)
                            .with_info_badge("3"),
                        ),
                        unbound_widgets::navigation_view::NavigationViewMenuItem::separator(),
                        unbound_widgets::navigation_view::NavigationViewMenuItem::item(
                            unbound_widgets::navigation_view::NavigationViewItem::new(
                                3,
                                "Analytics",
                            )
                            .with_icon(FluentIcon::Chart),
                        ),
                    ],
                )
                .pane_display_mode(
                    unbound_widgets::navigation_view::NavigationViewPaneDisplayMode::Left,
                )
                .open_pane_length(rect.size.x.clamp(
                    180.0,
                    unbound_widgets::navigation_view::NAVIGATION_VIEW_OPEN_PANE_LENGTH,
                ))
                .footer_menu_items(vec![
                    unbound_widgets::navigation_view::NavigationViewMenuItem::item(
                        unbound_widgets::navigation_view::NavigationViewItem::new(9, "Account")
                            .with_icon(FluentIcon::Sliders),
                    ),
                ]);
                let mut nav_state =
                    unbound_widgets::navigation_view::NavigationViewState::from_desc(&desc);
                nav_state.is_pane_open = sandbox.nav_demo_pane_open;
                let layout = desc.compute_layout(&nav_state);
                if layout
                    .pane_toggle_rect
                    .is_some_and(|r| r.contains_point(pos))
                {
                    sandbox.nav_demo_pane_open = !sandbox.nav_demo_pane_open;
                    return true;
                }
                for row in &layout.rows {
                    let in_viewport = layout.is_top
                        || matches!(
                            row.kind,
                            unbound_widgets::navigation_view::NavigationViewRowKind::FooterItem { .. }
                                | unbound_widgets::navigation_view::NavigationViewRowKind::Settings
                        )
                        || layout.menu_viewport_rect.contains_point(pos);
                    if in_viewport && row.rect.contains_point(pos) {
                        if let Some(item_id) = row.item_id() {
                            let idx = match item_id {
                                1 => Some(0),
                                2 => Some(1),
                                3 => Some(2),
                                9 => Some(3),
                                _ => None,
                            };
                            if let Some(i) = idx {
                                sandbox.selected_indices.insert(key, i);
                                return true;
                            }
                        }
                    }
                }
            }
            false
        }
        WidgetCatalogId::AddressBar => {
            if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let ab_r = Rect::new(
                    rect.origin.x,
                    rect.origin.y,
                    rect.size.x.min(620.0),
                    unbound_widgets::address_bar::ADDRESS_BAR_HEIGHT,
                );
                let desc = unbound_widgets::address_bar::AddressBarDesc::new(
                    ab_r,
                    sandbox.address_bar_segments.clone(),
                );
                let layout = unbound_widgets::address_bar::compute_layout(&desc);
                if layout.back_rect.is_some_and(|r| r.contains_point(pos)) {
                    if sandbox.address_bar_history_pos > 0 {
                        sandbox.address_bar_history_pos -= 1;
                        let target =
                            sandbox.address_bar_history[sandbox.address_bar_history_pos].clone();
                        sandbox.address_bar_depth = target.len();
                        sandbox.address_bar_segments = target;
                        sandbox.address_bar_editing = false;
                        sandbox.blur_text_widget();
                        return true;
                    }
                    return false;
                }
                if layout.forward_rect.is_some_and(|r| r.contains_point(pos)) {
                    if sandbox.address_bar_history_pos + 1 < sandbox.address_bar_history.len() {
                        sandbox.address_bar_history_pos += 1;
                        let target =
                            sandbox.address_bar_history[sandbox.address_bar_history_pos].clone();
                        sandbox.address_bar_depth = target.len();
                        sandbox.address_bar_segments = target;
                        sandbox.address_bar_editing = false;
                        sandbox.blur_text_widget();
                        return true;
                    }
                    return false;
                }
                if layout.up_rect.is_some_and(|r| r.contains_point(pos)) {
                    if sandbox.address_bar_segments.len() > 1 {
                        let mut parent = sandbox.address_bar_segments.clone();
                        parent.pop();
                        sandbox.navigate_address_bar(parent);
                        sandbox.address_bar_editing = false;
                        sandbox.blur_text_widget();
                        return true;
                    }
                    return false;
                }
                if layout.refresh_rect.is_some_and(|r| r.contains_point(pos)) {
                    sandbox.address_bar_refresh_count =
                        sandbox.address_bar_refresh_count.wrapping_add(1);
                    return true;
                }
                if !sandbox.address_bar_editing {
                    for seg_layout in &layout.segments {
                        if seg_layout.label_rect.contains_point(pos) {
                            let next = sandbox.address_bar_segments[..=seg_layout.index].to_vec();
                            sandbox.navigate_address_bar(next);
                            sandbox.selected_indices.insert(key, seg_layout.index);
                            return true;
                        }
                    }
                    if layout.address_rect.contains_point(pos) {
                        sandbox.address_bar_editing = true;
                        let joined = sandbox.address_bar_segments.join("/");
                        let edit = sandbox.text_edit_mut(WidgetCatalogId::AddressBar, &joined);
                        edit.set_text(&joined);
                        edit.select_all();
                        sandbox.focus_text_widget(WidgetCatalogId::AddressBar, &joined);
                        return true;
                    }
                } else if layout.address_rect.contains_point(pos) {
                    let joined = sandbox.address_bar_segments.join("/");
                    sandbox.focus_text_widget(WidgetCatalogId::AddressBar, &joined);
                    return true;
                }
            }
            false
        }
        WidgetCatalogId::BreadcrumbBar => {
            let target = if (10..13).contains(&part) {
                Some((part - 10) as usize)
            } else if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let crumbs = vec![
                    unbound_widgets::breadcrumb::Crumb::new(1, "Root"),
                    unbound_widgets::breadcrumb::Crumb::new(2, "src"),
                    unbound_widgets::breadcrumb::Crumb::new(3, "main.rs"),
                ];
                let desc = unbound_widgets::breadcrumb::BreadcrumbDesc::new(
                    Rect::new(rect.origin.x, rect.origin.y, rect.size.x, 28.0),
                    crumbs,
                );
                let slots = desc.layout(&[44.0, 36.0, 68.0]);
                slots
                    .iter()
                    .find(|slot| slot.rect.contains_point(pos))
                    .and_then(|slot| slot.crumb)
            } else {
                sub_idx.map(|i| i % 3)
            };
            if let Some(idx) = target {
                sandbox.selected_indices.insert(key, idx);
                true
            } else {
                false
            }
        }
        WidgetCatalogId::RatingControl => {
            if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let rating_r = Rect::new(
                    rect.origin.x,
                    rect.origin.y,
                    rect.size.x.min(200.0),
                    rect.size.y.min(36.0),
                );
                let gap = 8.0_f32;
                let sz = ((rating_r.width() - gap * 6.0) / 5.0)
                    .min(rating_r.height() - 8.0)
                    .clamp(12.0, 16.0);
                let start_x = rating_r.origin.x + gap;
                let stride = (sz + gap).max(1.0);
                let rel = ((pos.x - start_x) / stride).clamp(0.0, 5.0);
                let half_steps = (rel * 2.0).ceil().clamp(1.0, 10.0);
                sandbox.rating_value = half_steps * 0.5;
                sandbox.selected_indices.insert(
                    key,
                    (sandbox.rating_value.ceil() as usize).saturating_sub(1),
                );
                true
            } else {
                false
            }
        }
        WidgetCatalogId::PipsPager => {
            if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let pg_r = Rect::new(
                    rect.origin.x,
                    rect.origin.y,
                    rect.size.x.min(380.0),
                    rect.size.y.min(36.0),
                );
                let total_slots = 9usize;
                let gap = 4.0_f32;
                let pad = 4.0_f32;
                let slot_w = ((pg_r.width() - pad * 2.0 - gap * (total_slots - 1) as f32)
                    / total_slots as f32)
                    .max(18.0);
                let slot_h = (pg_r.height() - pad * 2.0).max(18.0);
                let desc =
                    unbound_widgets::pagination::PaginationDesc::new(pg_r, 12, sandbox.pips_page);
                let slots = desc.visible_slots();
                for idx in 0..total_slots {
                    let slot_r = Rect::new(
                        pg_r.origin.x + pad + idx as f32 * (slot_w + gap),
                        pg_r.origin.y + pad,
                        slot_w,
                        slot_h,
                    );
                    if slot_r.contains_point(pos) {
                        if idx == 0 {
                            sandbox.pips_page = sandbox.pips_page.saturating_sub(1).max(1);
                        } else if idx == total_slots - 1 {
                            sandbox.pips_page = (sandbox.pips_page + 1).min(12);
                        } else if let Some(target_page) = slots[idx - 1] {
                            sandbox.pips_page = target_page.clamp(1, 12);
                        } else {
                            return false;
                        }
                        sandbox
                            .selected_indices
                            .insert(key, sandbox.pips_page.saturating_sub(1));
                        return true;
                    }
                }
            }
            false
        }
        WidgetCatalogId::RadioButton => {
            let target = if (10..13).contains(&part) {
                Some((part - 10) as usize)
            } else if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let item_w = (rect.size.x / 3.0).clamp(96.0, 140.0);
                let idx = ((pos.x - rect.origin.x) / item_w).floor();
                (0.0..3.0).contains(&idx).then_some(idx as usize)
            } else {
                sub_idx.map(|i| i % 3)
            };
            if let Some(idx) = target {
                sandbox.selected_indices.insert(key, idx);
                true
            } else {
                false
            }
        }
        WidgetCatalogId::MenuBar => {
            let target = if (10..13).contains(&part) {
                Some((part - 10) as usize)
            } else if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let desc = unbound_widgets::menubar::MenuBarDesc::new(
                    Rect::new(
                        rect.origin.x,
                        rect.origin.y,
                        rect.size.x,
                        unbound_widgets::menubar::MENUBAR_HEIGHT,
                    ),
                    vec![
                        unbound_widgets::menubar::MenuBarItem::new(1, "File"),
                        unbound_widgets::menubar::MenuBarItem::new(2, "Edit"),
                        unbound_widgets::menubar::MenuBarItem::new(3, "View"),
                    ],
                );
                let rects = desc.layout(&[44.0, 44.0, 48.0]);
                rects
                    .iter()
                    .enumerate()
                    .find(|(_, (r, _))| r.contains_point(pos))
                    .map(|(idx, _)| idx)
            } else {
                sub_idx.map(|i| i % 3)
            };
            if let Some(idx) = target {
                sandbox.selected_indices.insert(key, idx);
                true
            } else {
                false
            }
        }
        WidgetCatalogId::Stepper => {
            let target = if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let rel = ((pos.x - rect.origin.x) / rect.size.x.max(1.0)).clamp(0.0, 0.999);
                Some((rel * 3.0).floor() as usize)
            } else {
                sub_idx.map(|i| i % 3)
            };
            if let Some(idx) = target {
                sandbox.selected_indices.insert(key, idx);
                true
            } else {
                false
            }
        }
        WidgetCatalogId::ExpanderGroup => {
            let target = if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let mid_y = rect.origin.y + rect.size.y * 0.5;
                Some(usize::from(pos.y >= mid_y))
            } else {
                sub_idx.map(|i| i % 2)
            };
            if let Some(idx) = target {
                sandbox.selected_indices.insert(key, idx);
                true
            } else {
                false
            }
        }
        WidgetCatalogId::FlipView => {
            let cur = sandbox.selected_indices.get(&key).copied().unwrap_or(0);
            let next = if let (Some(pos), Some(rect)) = (click_pos, stage) {
                if pos.x < rect.origin.x + rect.size.x * 0.5 {
                    (cur + 4) % 5
                } else {
                    (cur + 1) % 5
                }
            } else {
                (cur + 1) % 5
            };
            sandbox.selected_indices.insert(key, next);
            true
        }
        WidgetCatalogId::Table | WidgetCatalogId::ListBox | WidgetCatalogId::ListView => {
            let target = if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let row_y = (pos.y - rect.origin.y - 32.0).max(0.0);
                Some(((row_y / 30.0).floor() as usize).min(2))
            } else {
                sub_idx.map(|i| i % 3)
            };
            if let Some(idx) = target {
                sandbox.selected_indices.insert(key, idx);
                true
            } else {
                false
            }
        }
        WidgetCatalogId::TreeTable
        | WidgetCatalogId::VirtualMasonry
        | WidgetCatalogId::MenuFlyout
        | WidgetCatalogId::ContextMenu
        | WidgetCatalogId::CommandBar
        | WidgetCatalogId::CanvasToolbar
        | WidgetCatalogId::ComboBox
        | WidgetCatalogId::Cascader
        | WidgetCatalogId::DataGrid
        | WidgetCatalogId::Masonry
        | WidgetCatalogId::Chart
        | WidgetCatalogId::Timeline
        | WidgetCatalogId::TimelineTrack
        | WidgetCatalogId::Transfer
        | WidgetCatalogId::TreeView
        | WidgetCatalogId::DatePicker
        | WidgetCatalogId::TimePicker
        | WidgetCatalogId::GenericDataTable
        | WidgetCatalogId::PipelineView
        | WidgetCatalogId::GridView
        | WidgetCatalogId::SwipeControl
        | WidgetCatalogId::ItemsView
        | WidgetCatalogId::OrbitView
        | WidgetCatalogId::BladeView
        | WidgetCatalogId::RadioButtons => {
            if let Some(idx) = sub_idx {
                sandbox.selected_indices.insert(key, idx);
                true
            } else {
                false
            }
        }
        WidgetCatalogId::CalendarView => {
            if let (Some(pos), Some(rect)) = (click_pos, sandbox.calendar_stage_rect.get()) {
                let desc = DatePickerDesc::new(rect);
                sandbox.calendar_view.handle_click(&desc, pos)
            } else {
                false
            }
        }
        WidgetCatalogId::DateRangePicker => {
            if let (Some(pos), Some(rect)) = (click_pos, sandbox.date_range_stage_rect.get()) {
                let desc = DatePickerDesc::new(rect);
                sandbox.date_range_picker.handle_click(&desc, pos)
            } else {
                false
            }
        }
        WidgetCatalogId::CalendarDatePicker => {
            if let (Some(pos), Some(rect)) =
                (click_pos, sandbox.calendar_date_picker_stage_rect.get())
            {
                use unbound_widgets::UiWidget;
                let desc = unbound_widgets::calendar_date_picker::CalendarDatePickerDesc::new(rect);
                let event = unbound_widgets::WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos,
                    click_count: 1,
                    shift: false,
                };
                desc.reduce(
                    &mut sandbox.calendar_date_picker,
                    rect,
                    &event,
                    &unbound_widgets::WidgetReduceCtx::default(),
                )
                .is_consumed()
            } else {
                false
            }
        }
        WidgetCatalogId::Slider => {
            if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let ctrl_rect = Rect::new(
                    rect.origin.x,
                    rect.origin.y,
                    rect.size.x.min(320.0),
                    rect.size.y.min(36.0),
                );
                let desc =
                    unbound_widgets::slider::SliderDesc::new(ctrl_rect, "Gap", 0.0, 0.0, 100.0)
                        .with_step(1.0);
                let val = unbound_widgets::slider::value_from_pointer(pos, &desc);
                sandbox.slider_values.insert(key, val);
                true
            } else {
                false
            }
        }
        WidgetCatalogId::RangeSelector
        | WidgetCatalogId::ScrollView
        | WidgetCatalogId::ColorPicker
        | WidgetCatalogId::GradientEditor
        | WidgetCatalogId::CurveEditor
        | WidgetCatalogId::ImageCropper => {
            if let (Some(pos), Some(rect)) = (click_pos, stage) {
                let t = ((pos.x - rect.origin.x) / rect.size.x.max(1.0)).clamp(0.0, 1.0);
                sandbox.slider_values.insert(key, (t * 100.0).round());
                true
            } else {
                false
            }
        }
        WidgetCatalogId::ProgressBar
        | WidgetCatalogId::ProgressRing
        | WidgetCatalogId::AspectRatioBox
        | WidgetCatalogId::Ruler
        | WidgetCatalogId::PerformanceMonitor
        | WidgetCatalogId::TaskHud
        | WidgetCatalogId::RefreshContainer
        | WidgetCatalogId::RadialGauge
        | WidgetCatalogId::HexView
        | WidgetCatalogId::PixelInspector
        | WidgetCatalogId::Viewport2D
        | WidgetCatalogId::CustomViewport => false,
        WidgetCatalogId::TagInput => {
            if let (Some(pos), Some(rect)) =
                (click_pos, sandbox.tag_input_stage_rect.get().or(stage))
            {
                let desc = unbound_widgets::tag_input::TagInputDesc::new(rect);
                let layout =
                    unbound_widgets::tag_input::layout_tags(&desc, &sandbox.tag_input, |s| {
                        s.chars().count() as f32 * 7.2
                    });
                for (i, close_r) in layout.close.iter().enumerate() {
                    if close_r.contains_point(pos) {
                        sandbox.tag_input.delete_tag(i);
                        return true;
                    }
                }
                for chip_r in &layout.chips {
                    if chip_r.contains_point(pos) {
                        sandbox.focus_text_widget(WidgetCatalogId::TagInput, "");
                        return true;
                    }
                }
            }
            sandbox.focus_text_widget(WidgetCatalogId::TagInput, "");
            true
        }
        WidgetCatalogId::TextBox
        | WidgetCatalogId::TerminalView
        | WidgetCatalogId::TextBoxMultiline
        | WidgetCatalogId::PasswordBox
        | WidgetCatalogId::AutoSuggestBox
        | WidgetCatalogId::ComboBoxEditable
        | WidgetCatalogId::PinInput
        | WidgetCatalogId::HotkeyInput
        | WidgetCatalogId::CodeEditor
        | WidgetCatalogId::RichEditBox
        | WidgetCatalogId::RichSuggestBox
        | WidgetCatalogId::NumberBox
        | WidgetCatalogId::ExpressionNumberBox => {
            let default = ComponentSandboxState::default_text_for(id);
            sandbox.focus_text_widget(id, default);
            true
        }
    }
}

pub fn collapsible_demo_tree_roots() -> Vec<unbound_world::virtualize::TreeRow> {
    use unbound_world::virtualize::TreeRow;
    vec![
        TreeRow::new(1, 0, true),
        TreeRow::new(5, 0, true),
        TreeRow::new(8, 0, true),
    ]
}

pub fn collapsible_demo_tree_children(id: u64) -> Vec<unbound_world::virtualize::TreeRow> {
    use unbound_world::virtualize::TreeRow;
    match id {
        1 => vec![
            TreeRow::new(2, 1, false),
            TreeRow::new(3, 1, false),
            TreeRow::new(4, 1, false),
        ],
        5 => vec![TreeRow::new(6, 1, false), TreeRow::new(7, 1, false)],
        8 => vec![TreeRow::new(9, 1, false), TreeRow::new(10, 1, false)],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;
    use unbound_widgets::text_input::TextInputEvent;
    use unbound_widgets::{SearchBoxDesc, SearchBoxEvent, SearchBoxKey, reduce_search_box};

    fn test_desc() -> SearchBoxDesc {
        SearchBoxDesc::new(Rect::new(0.0, 0.0, 320.0, 32.0))
            .with_items(build_showcase_search_items(Locale::EnUs, "Component"))
    }

    #[test]
    fn search_box_matches_both_pages_and_catalog_components() {
        let desc = test_desc();
        let mut state = GalleryState {
            search: ShowcaseSearchBox::with_text("Accordion"),
            ..Default::default()
        };
        let hits = state.search.inner.resolve_items(&desc);
        assert!(
            hits.iter().any(|h| {
                parse_search_item_id(&h.item.id)
                    == Some(SearchHit::Component(WidgetCatalogId::ExpanderGroup))
            }),
            "搜索 Accordion 应命中对应组件卡片"
        );

        let _ = reduce_search_box(
            &desc,
            &mut state.search.inner,
            &SearchBoxEvent::Text(TextInputEvent::SelectAll),
        );
        let _ = reduce_search_box(
            &desc,
            &mut state.search.inner,
            &SearchBoxEvent::Text(TextInputEvent::Insert("地址栏".to_owned())),
        );
        let addr_hits = state.search.inner.resolve_items(&desc);
        assert!(
            addr_hits.iter().any(|h| {
                parse_search_item_id(&h.item.id)
                    == Some(SearchHit::Component(WidgetCatalogId::AddressBar))
            }),
            "中文搜索 '地址栏' 应命中 AddressBar"
        );

        state.search.clear_query();
        let _ = reduce_search_box(
            &desc,
            &mut state.search.inner,
            &SearchBoxEvent::Text(TextInputEvent::Insert("voseqi".to_owned())),
        );
        assert!(
            !state.search.inner.resolve_items(&desc).is_empty(),
            "小鹤双拼 'voseqi'（着色器）应命中相关页面或组件"
        );

        state.search.clear_query();
        let _ = reduce_search_box(
            &desc,
            &mut state.search.inner,
            &SearchBoxEvent::Text(TextInputEvent::Insert("Button".to_owned())),
        );
        let btn_hits = state.search.inner.resolve_items(&desc);
        assert!(
            btn_hits.iter().any(|h| {
                parse_search_item_id(&h.item.id) == Some(SearchHit::Page(PageId::Buttons))
            }),
            "搜索 Button 应命中页面"
        );
    }

    #[test]
    fn search_box_ranks_exact_match_first() {
        let desc = test_desc();
        let mut state = GalleryState {
            search: ShowcaseSearchBox::with_text("toggle_button"),
            ..Default::default()
        };
        let hits = state.search.inner.resolve_items(&desc);
        assert_eq!(
            hits.first().and_then(|h| parse_search_item_id(&h.item.id)),
            Some(SearchHit::Component(WidgetCatalogId::ToggleButton)),
            "完全匹配应排第一"
        );
    }

    #[test]
    fn search_box_mru_history_and_clear() {
        let desc = test_desc();
        let mut state = GalleryState::default();
        let _ = reduce_search_box(
            &desc,
            &mut state.search.inner,
            &SearchBoxEvent::ClickTrigger { now_ms: 10 },
        );
        let _ = reduce_search_box(
            &desc,
            &mut state.search.inner,
            &SearchBoxEvent::Text(TextInputEvent::Insert("Colors".to_owned())),
        );
        let outcome = reduce_search_box(
            &desc,
            &mut state.search.inner,
            &SearchBoxEvent::Key {
                key: SearchBoxKey::Enter,
                ctrl: false,
                alt: false,
                shift: false,
            },
        );
        assert!(outcome.submitted.is_some());
        state.search.clear_query();
        let empty_resolved = state.search.inner.resolve_items(&desc);
        assert!(empty_resolved.first().is_some_and(|item| item.is_history));

        let hist_id = empty_resolved[0].item.id.clone();
        assert!(state.search.inner.delete_history_item(&hist_id));
        state.search.inner.push_history("Buttons", "Buttons");
        state.search.inner.clear_history();
        assert!(state.search.inner.history.is_empty());
    }
}
