mod capabilities;
mod devtools;
mod focus;
pub(crate) mod helpers;
mod input;
mod overlay;
mod scroll;
mod window;

pub use capabilities::{
    AppHealthSnapshot, AppVersionInfo, BuiltinLifecycleCapabilityProvider,
    CAPABILITY_APP_CAPABILITIES, CAPABILITY_APP_GRACEFUL_EXIT, CAPABILITY_APP_HEALTH,
    CAPABILITY_APP_VERSION, CAPABILITY_PROTOCOL_VERSION, CapabilityRegistrar, GracefulExitDecision,
    build_capabilities_introspection_payload, builtin_lifecycle_capability_specs,
    is_builtin_lifecycle_capability,
};

pub(crate) use helpers::{
    NavSidebarIconWidget, build_vram_readback_request_for_resource,
    context_menu_quick_action_phases, context_menu_row_phases, extract_platform_window_handles,
    normalize_monitor_id, primitive_screen_damage_rect, push_resolved_widget_output,
    push_resolved_widget_output_with_owner, resolve_menu_item_icons, resolve_quick_action_icons,
    resolve_widget_output_icons, scrollbar_is_hovered, scrollbar_thumb_rect_for,
    scrollbar_track_rect_for,
};
pub use helpers::{rasterize_drag_snapshot_composite, resolve_widget_icon};

use crate::ActiveAddressBarOverlay;
use crate::ActiveContentAnimations;
use crate::ActiveSearchBoxOverlay;
use crate::ActiveSelectPopup;
use crate::AnimationDemand;
use crate::AnimationDemandTracker;
use crate::AppContext;
use crate::AppEvent;
use crate::AppKey;
use crate::CaptureRequest;
use crate::DataDragRequest;
use crate::DirtyFlags;
use crate::EdgeAutoScrollLease;
use crate::ErasedUiWidget;
use crate::InspectDiagnostic;
use crate::ItemReorderDragRequest;
use crate::LogicalViewportArea;
use crate::ManagedTooltipState;
use crate::MarqueeDragRequest;
use crate::Modifiers;
use crate::PendingSelectCommit;
use crate::PendingWidget;
use crate::ROOT;
use crate::SelectOptionClickOutcome;
use crate::SharedAppWaker;
use crate::TabHitTarget;
use crate::TabSubHit;
use crate::TreeViewScrollSync;
use crate::ViewBuilder;
use crate::ViewContext;
use crate::WidgetSpec;
use crate::appearance::AppearanceIntent;
use crate::apply_font_families_to_engine;
use crate::assets::AssetHub;
use crate::assets::ExternalTextureHandle;
use crate::assets::ExternalTextureOp;
use crate::assets::ManagedExternalTextureOp;
use crate::assets::TextureBlurRequest;
use crate::auto_scroll_cursor;
use crate::bc7_assets::Bc7GpuOp;
use crate::canvas_camera::CanvasCamera2D;
use crate::caret_blink::CaretBlinkController;
use crate::clipboard_screenshot::ClipboardScreenshotError;
use crate::clipboard_screenshot::ContextMenuScreenshotPolicy;
use crate::clipboard_screenshot::PendingClipboardScreenshot;
use crate::collapsible_split_pane::CollapsiblePaneRuntimeState;
use crate::collapsible_split_pane::CollapsiblePaneSettledCallback;
use crate::content_shield::DEFAULT_DEFERRED_MINIMIZE_TIMEOUT_MS;
use crate::content_transition::ContentTransitionHostState;
use crate::content_transition::LoadingScopeState;
use crate::devtools_input_host;
use crate::dialogs;
use crate::external_drag_probe;
use crate::external_drag_probe::DeferredExternalDropValidation;
use crate::external_drag_probe::DragHudCarrier;
use crate::external_drag_probe::ExternalDragHudContext;
use crate::external_drag_probe::ExternalDragHudOverride;
use crate::external_drag_probe::ExternalDragProbeHandle;
use crate::external_drag_probe::ExternalDragProbeSnapshot;
use crate::external_drag_probe::MANAGED_EXTERNAL_DRAG_HUD_KEY;
use crate::external_drag_probe::build_external_drop_hint_from_payload;
use crate::external_drag_probe::extract_path_display_name;
use crate::external_drag_probe::extract_url_summary;
use crate::external_drag_probe::resolve_drag_hud_carrier;
use crate::form::FormBindingStore;
use crate::form::WidgetValue;
use crate::i18n::LayoutDirection;
use crate::inspector;
use crate::inspector::EventTrace;
use crate::inspector::Inspector;
use crate::key_scope::KeyScope;
use crate::keyboard_dispatch;
use crate::layout_pending;
use crate::local_hover::LocalHoverState;
use crate::memo::MemoStats;
use crate::memo::ViewMemoCache;
use crate::millis;
use crate::mix_key;
use crate::overlay_manager::OverlayManager;
use crate::panel_stack::PanelStackRuntimeState;
use crate::path_picker_drop::PathPickerDropEvaluation;
use crate::path_picker_drop::PathPickerDropOutcome;
use crate::path_picker_drop::PathPickerDropTargetInfo;
use crate::path_picker_drop::PathPickerDropTargetSnapshot;
use crate::path_picker_drop::PathPickerDropTargetsHandle;
use crate::path_picker_drop::PathPickerOverlayLayer;
use crate::performance::FrameTelemetryInput;
use crate::performance::MANAGED_PERF_MONITOR_KEY;
use crate::performance::PerformanceCollector;
use crate::performance::is_perf_monitor_focus_id;
use crate::performance::is_perf_monitor_key;
use crate::persistence::AxisDesiredSize;
use crate::persistence::PersistedPanelStackState;
use crate::persistence::PersistedUiStateSnapshot;
use crate::persistence::ScrollPersistenceManager;
use crate::presence::DynamicSplitPanesRuntimeState;
use crate::presence::PresenceRuntimeState;
use crate::presence::TransitionScopeContext;
use crate::render_capture_store::RenderCaptureStore;
use crate::resizable_popup::PopupResizeReset;
use crate::resizable_popup::PopupResizeSession;
use crate::resizable_popup::ResizableSpec;
use crate::scale_osd::MANAGED_SCALE_OSD_KEY;
use crate::scale_osd::ScaleOsdFrame;
use crate::scale_text_style;
use crate::scheduler::AppWaker;
use crate::scheduler::TimerQueue;
use crate::settings::select_popup_key;
use crate::snapshot_cache_pool::ActivePreviewCaptureScheduler;
use crate::snapshot_cache_pool::ActivePreviewCaptureTarget;
use crate::snapshot_cache_pool::PostFrameRoiCaptureTicket;
use crate::snapshot_cache_pool::ResolvedPreviewTexture;
use crate::snapshot_cache_pool::SnapshotCacheKey;
use crate::snapshot_cache_pool::SnapshotCachePool;
use crate::snapshot_cache_pool::WindowSnapshotPoolBinding;
use crate::snapshot_cache_pool::WindowSnapshotSyncReport;
use crate::snapshot_cache_pool::dpi_scale_to_bucket;
use crate::snapshot_cache_pool::viewport_to_bucket;
use crate::state_store::LifecycleEvent;
use crate::state_store::WidgetStateStore;
use crate::telemetry::AllocatorStatsProvider;
use crate::telemetry::FrameworkRamBreakdown;
use crate::telemetry::RamLedger;
use crate::telemetry::VramLedgerSnapshot;
use crate::telemetry::collect_ram_ledger;
use crate::text_copy_fallback;
use crate::text_copy_fallback::{
    BUILTIN_COPY_TEXT_MENU_ID, BUILTIN_CUT_TEXT_MENU_ID, BUILTIN_PASTE_TEXT_MENU_ID,
    BUILTIN_SELECT_ALL_MENU_ID,
};
use crate::tile_assets::TileAtlasOp;
use crate::tray::ManagedTrayHost;
use crate::tray::TrayCustomMenuRequest;
use crate::tray::TrayMenuPresentationOutcome;
use crate::tray::TrayMenuPresentationPolicy;
use crate::tray::TrayMenuRequestId;
use crate::ui_state_scope::UiStateScope;
use crate::video::VideoSurfaceOp;
use crate::window_content_overlay::WindowContentOverlayState;
use accesskit::Role;
use crossbeam_channel::Receiver;
use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
use unbound_a11y::A11yAction;
use unbound_a11y::SemanticIntent;
use unbound_a11y::SemanticRegion;
use unbound_a11y::SemanticRegionSpace;
use unbound_abi::Edges;
use unbound_abi::LayerTier;
use unbound_abi::NodeFlags;
use unbound_abi::RawNodeDesc;
use unbound_anim::MotionPolicy;
use unbound_gpu::VideoUploadTier;
use unbound_gpu::atlas::AtlasUpload;
use unbound_gpu::data::GpuClipNode;
use unbound_gpu::data::GpuPayload;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_gpu::data::GpuTransform;
use unbound_gpu::data::PrimType;
use unbound_input::CommandId;
use unbound_input::CommandMeta;
use unbound_input::CommandRegistry;
use unbound_input::CommandSource;
use unbound_input::CursorKind;
use unbound_input::EffectiveBinding;
use unbound_input::FocusManager;
use unbound_input::InputChord;
use unbound_input::InputSequence;
use unbound_input::KeymapOverrides;
use unbound_input::MouseButton;
use unbound_input::PointerButton;
use unbound_input::PointerTargetContext;
use unbound_input::Router;
use unbound_input::ShortcutConflict;
use unbound_input::ShortcutContextStack;
use unbound_input::ShortcutEngine;
use unbound_input::ShortcutInputEvent;
use unbound_input::TriggerPhase;
use unbound_input::detect_conflicts;
use unbound_input::is_forbidden_global_left_click;
use unbound_input::{F6Result, FocusCause, FocusId, ScopeId};
use unbound_layout::LayoutEngine;
use unbound_layout::LayoutStats;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_platform::WindowBackdropMaterial;
use unbound_platform::WindowRegion;
use unbound_platform::{ClipboardProvider, SystemSessionEvent};
use unbound_text::GlyphCache;
use unbound_text::TextEngine;
use unbound_theme::ThemeKind;
use unbound_widgets::BackdropRequest;
use unbound_widgets::ControlState;
use unbound_widgets::CpuStageTiming;
use unbound_widgets::LayerTierOverflowRecord;
use unbound_widgets::PerformanceMonitorDesc;
use unbound_widgets::PersistedReorderLayout;
use unbound_widgets::SKELETON_PERIOD;
use unbound_widgets::SanitizeConfig;
use unbound_widgets::SceneCollector;
use unbound_widgets::diff::SceneDiff;
use unbound_widgets::diff::diff_primitives_with_damage;
use unbound_workspace::ActiveDragKind;
use unbound_workspace::DragConflict;
use unbound_workspace::DragEntryKind;
use unbound_workspace::DragGuardPhase;
use unbound_workspace::DragGuardProfile;
use unbound_workspace::DragPathEntry;
use unbound_workspace::DragPayloadSummary;
use unbound_workspace::DragSessionArbitrator;
use unbound_workspace::DropCommitGrant;
use unbound_workspace::DropCommitVerdict;
use unbound_workspace::DropEffect;
use unbound_workspace::DropResponse;
use unbound_workspace::DropSafetyClass;
use unbound_workspace::DropTargetId;
use unbound_workspace::GlobalDragState;
use unbound_world::NodeId;
use unbound_world::UiWorld;

#[inline]
pub(crate) fn live_sub_widget_rect(
    sub_widget_rects: &FxHashMap<u64, (Rect, u64)>,
    layout_revision: u64,
    key: u64,
) -> Option<Rect> {
    sub_widget_rects
        .get(&key)
        .and_then(|&(rect, rev)| (rev == layout_revision).then_some(rect))
}

pub struct LayoutQuery<'a> {
    pub(crate) mounted_widgets: &'a FxHashMap<u64, (Rect, Arc<dyn ErasedUiWidget>)>,
    pub(crate) sub_widget_rects: &'a FxHashMap<u64, (Rect, u64)>,
    pub(crate) layout_revision: u64,
    pub(crate) node_keys: &'a FxHashMap<u64, NodeId>,
    pub(crate) world: &'a UiWorld,
    pub(crate) viewport: Vec2,
    pub(crate) widget_state: &'a Rc<RefCell<WidgetStateStore>>,
}

impl LayoutQuery<'_> {
    #[must_use]
    pub fn widget_rect(&self, key: u64) -> Option<Rect> {
        self.mounted_widgets
            .get(&key)
            .map(|(rect, _)| *rect)
            .or_else(|| live_sub_widget_rect(self.sub_widget_rects, self.layout_revision, key))
            .or_else(|| {
                self.node_keys
                    .get(&key)
                    .and_then(|node| self.world.get(*node))
                    .map(|node| node.world_rect)
            })
    }

    #[must_use]
    pub const fn viewport(&self) -> Vec2 {
        self.viewport
    }

    #[must_use]
    pub fn viewport_rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.viewport.x, self.viewport.y)
    }

    #[must_use]
    pub fn scroll_offset(&self, key: u64) -> Vec2 {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(key)
            .map_or(Vec2::ZERO, unbound_widgets::ScrollState::offset)
    }
}

pub trait Application {
    type State: 'static;

    fn init(&mut self, ctx: &mut AppContext) -> Self::State;

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome;

    fn lifecycle(&mut self, _state: &mut Self::State, _event: LifecycleEvent) -> DirtyFlags {
        DirtyFlags::NONE
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>);

    fn draw_scale_osd(
        &mut self,
        _state: &Self::State,
        _frame: &ScaleOsdFrame,
        _view: &mut ViewBuilder<'_>,
    ) -> bool {
        false
    }

    fn override_external_drag_hud(
        &mut self,
        _state: &Self::State,
        _hud_ctx: &ExternalDragHudContext<'_>,
    ) -> ExternalDragHudOverride {
        ExternalDragHudOverride::default()
    }

    fn on_after_layout(
        &mut self,
        _state: &mut Self::State,
        _layout: &LayoutQuery<'_>,
        _ctx: &mut AppContext,
    ) -> DirtyFlags {
        DirtyFlags::NONE
    }

    fn snapshot_state(&self, _state: &Self::State) -> Option<Arc<dyn Any>> {
        None
    }

    fn restore_state(&mut self, _state: &mut Self::State, _snapshot: &dyn Any) {}

    fn on_app_exit(&mut self, _state: &mut Self::State, _ctx: &mut AppContext) {}

    fn capabilities(&self) -> Vec<crate::capability::CapabilitySpec> {
        Vec::new()
    }

    fn register_capabilities(&self, _registrar: &mut CapabilityRegistrar) {}

    fn on_capability(
        &mut self,
        _state: &mut Self::State,
        method: &str,
        _params: serde_json::Value,
        _ctx: &crate::capability::InvocationContext,
        _app_ctx: &mut AppContext,
    ) -> crate::capability::CapabilityResult {
        Err(crate::capability::CapabilityError::not_found(
            format!("unknown capability `{method}`"),
            Some(method.to_owned()),
        ))
    }

    fn on_graceful_exit(
        &mut self,
        _state: &mut Self::State,
        _ctx: &mut AppContext,
    ) -> GracefulExitDecision {
        GracefulExitDecision::Allow
    }

    fn on_health_check(
        &self,
        _state: &Self::State,
        _ctx: &AppContext,
    ) -> Option<serde_json::Value> {
        None
    }

    fn app_version_info(&self) -> Option<AppVersionInfo> {
        None
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WindowClosePolicy {
    #[default]
    ExitOnLastWindow,
    HideToTray,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CloseAction {
    Exit,
    HideToTray,
    DispatchToApp,
}

#[must_use]
pub const fn decide_window_close(
    policy: WindowClosePolicy,
    visible_window_count: usize,
    has_live_tray: bool,
) -> CloseAction {
    match policy {
        WindowClosePolicy::HideToTray => {
            if visible_window_count <= 1 {
                if has_live_tray {
                    CloseAction::HideToTray
                } else {
                    CloseAction::Exit
                }
            } else {
                CloseAction::DispatchToApp
            }
        }
        WindowClosePolicy::ExitOnLastWindow | WindowClosePolicy::Custom => {
            CloseAction::DispatchToApp
        }
    }
}

#[must_use]
pub const fn should_exit_windowless(visible_window_count: usize, has_live_tray: bool) -> bool {
    visible_window_count == 0 && !has_live_tray
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowResidencyState {
    pub(crate) visible: bool,
    pub(crate) hidden_to_tray: bool,
}

impl Default for WindowResidencyState {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowResidencyState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            visible: true,
            hidden_to_tray: false,
        }
    }

    #[must_use]
    pub const fn is_visible(&self) -> bool {
        self.visible
    }

    #[must_use]
    pub const fn is_hidden_to_tray(&self) -> bool {
        self.hidden_to_tray
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        if visible {
            self.hidden_to_tray = false;
        }
    }

    pub fn mark_hidden_to_tray(&mut self) {
        self.visible = false;
        self.hidden_to_tray = true;
    }

    #[must_use]
    pub fn handle_close_request(
        &mut self,
        policy: WindowClosePolicy,
        visible_window_count: usize,
        has_live_tray: bool,
    ) -> CloseAction {
        let action = decide_window_close(policy, visible_window_count, has_live_tray);
        if action == CloseAction::HideToTray {
            self.mark_hidden_to_tray();
        }
        action
    }

    #[must_use]
    pub fn should_restore_on_tray_activate(&mut self, policy: WindowClosePolicy) -> bool {
        if policy == WindowClosePolicy::HideToTray && !self.visible {
            self.visible = true;
            self.hidden_to_tray = false;
            true
        } else {
            false
        }
    }

    #[must_use]
    pub const fn should_exit_zombie(&self, has_live_tray: bool) -> bool {
        should_exit_windowless(if self.visible { 1 } else { 0 }, has_live_tray)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DeferredRevealAction {
    pub activate_foreground: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DeferredRevealState {
    pub(crate) pending: bool,
    pub(crate) activate_foreground: bool,
    pub(crate) cloak_before_reveal: bool,
    pub(crate) shield_protected: bool,
}

impl DeferredRevealState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pending: false,
            activate_foreground: false,
            cloak_before_reveal: false,
            shield_protected: false,
        }
    }

    #[must_use]
    pub const fn is_pending(&self) -> bool {
        self.pending
    }

    #[must_use]
    pub const fn is_cloak_before_reveal(&self) -> bool {
        self.pending && self.cloak_before_reveal
    }

    #[must_use]
    pub const fn is_shield_protected(&self) -> bool {
        self.pending && self.shield_protected
    }

    #[must_use]
    pub const fn wants_activate_foreground(&self) -> bool {
        self.pending && self.activate_foreground
    }

    pub fn request_show(&mut self, currently_visible: bool, activate_foreground: bool) -> bool {
        if !currently_visible || self.pending {
            self.pending = true;
            self.activate_foreground |= activate_foreground;
            true
        } else {
            false
        }
    }

    pub fn request_cloaked_reveal(
        &mut self,
        activate_foreground: bool,
        shield_protected: bool,
    ) -> bool {
        self.pending = true;
        self.cloak_before_reveal = true;
        self.shield_protected |= shield_protected;
        self.activate_foreground |= activate_foreground;
        true
    }

    pub fn note_activate_foreground(&mut self) -> bool {
        if self.pending {
            self.activate_foreground = true;
            true
        } else {
            false
        }
    }

    pub fn cancel(&mut self) -> bool {
        let was_pending = self.pending;
        self.pending = false;
        self.activate_foreground = false;
        self.cloak_before_reveal = false;
        self.shield_protected = false;
        was_pending
    }

    #[must_use]
    pub fn on_frame_presented(&mut self) -> Option<DeferredRevealAction> {
        if !self.pending {
            return None;
        }
        let action = DeferredRevealAction {
            activate_foreground: self.activate_foreground,
        };
        self.pending = false;
        self.activate_foreground = false;
        self.cloak_before_reveal = false;
        self.shield_protected = false;
        Some(action)
    }

    #[must_use]
    pub fn fallback_reveal(&mut self) -> Option<DeferredRevealAction> {
        if self.shield_protected {
            return None;
        }
        self.on_frame_presented()
    }

    #[must_use]
    pub fn finish_after_clear_color_fallback(&mut self) -> Option<DeferredRevealAction> {
        self.on_frame_presented()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DeferredHideTarget {
    #[default]
    Hide,
    Minimize,
}

pub const DEFAULT_DEFERRED_HIDE_TIMEOUT_MS: u64 = 80;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DeferredHideState {
    pub(crate) deadline: Option<std::time::Instant>,
    pub(crate) target: DeferredHideTarget,
}

impl DeferredHideState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            deadline: None,
            target: DeferredHideTarget::Hide,
        }
    }

    #[must_use]
    pub const fn is_pending(&self) -> bool {
        self.deadline.is_some()
    }

    #[must_use]
    pub const fn target(&self) -> Option<DeferredHideTarget> {
        if self.deadline.is_some() {
            Some(self.target)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn is_pending_hide(&self) -> bool {
        self.deadline.is_some() && matches!(self.target, DeferredHideTarget::Hide)
    }

    #[must_use]
    pub const fn is_pending_minimize(&self) -> bool {
        self.deadline.is_some() && matches!(self.target, DeferredHideTarget::Minimize)
    }

    #[must_use]
    pub const fn deadline(&self) -> Option<std::time::Instant> {
        self.deadline
    }

    pub fn request_hide(&mut self, currently_visible: bool, now: std::time::Instant) -> bool {
        self.request_hide_with_timeout(
            currently_visible,
            now,
            std::time::Duration::from_millis(DEFAULT_DEFERRED_HIDE_TIMEOUT_MS),
        )
    }

    pub fn request_hide_with_timeout(
        &mut self,
        currently_visible: bool,
        now: std::time::Instant,
        timeout: std::time::Duration,
    ) -> bool {
        self.request_target_with_timeout(DeferredHideTarget::Hide, currently_visible, now, timeout)
    }

    pub fn request_minimize(&mut self, currently_visible: bool, now: std::time::Instant) -> bool {
        self.request_minimize_with_timeout(
            currently_visible,
            now,
            std::time::Duration::from_millis(DEFAULT_DEFERRED_MINIMIZE_TIMEOUT_MS),
        )
    }

    pub fn request_minimize_with_timeout(
        &mut self,
        currently_visible: bool,
        now: std::time::Instant,
        timeout: std::time::Duration,
    ) -> bool {
        self.request_target_with_timeout(
            DeferredHideTarget::Minimize,
            currently_visible,
            now,
            timeout,
        )
    }

    fn request_target_with_timeout(
        &mut self,
        target: DeferredHideTarget,
        currently_visible: bool,
        now: std::time::Instant,
        timeout: std::time::Duration,
    ) -> bool {
        if !currently_visible && self.deadline.is_none() {
            return false;
        }
        let next_deadline = now + timeout;
        self.deadline = Some(match self.deadline {
            Some(existing) => existing.min(next_deadline),
            None => next_deadline,
        });
        self.target = target;
        true
    }

    pub fn cancel(&mut self) -> bool {
        let was_pending = self.deadline.take().is_some();
        self.target = DeferredHideTarget::Hide;
        was_pending
    }

    #[must_use]
    pub fn on_frame_presented_target(&mut self) -> Option<DeferredHideTarget> {
        let target = self.target;
        let consumed = self.deadline.take().is_some();
        self.target = DeferredHideTarget::Hide;
        consumed.then_some(target)
    }

    #[must_use]
    pub fn on_frame_presented(&mut self) -> bool {
        self.on_frame_presented_target().is_some()
    }

    #[must_use]
    pub fn fallback_target(&mut self) -> Option<DeferredHideTarget> {
        self.on_frame_presented_target()
    }

    #[must_use]
    pub fn fallback_hide(&mut self) -> bool {
        self.fallback_target().is_some()
    }

    #[must_use]
    pub fn is_timed_out(&self, now: std::time::Instant) -> bool {
        self.deadline.is_some_and(|deadline| now >= deadline)
    }

    #[must_use]
    pub fn poll_timeout_target(&mut self, now: std::time::Instant) -> Option<DeferredHideTarget> {
        if self.is_timed_out(now) {
            self.on_frame_presented_target()
        } else {
            None
        }
    }

    #[must_use]
    pub fn poll_timeout(&mut self, now: std::time::Instant) -> bool {
        self.poll_timeout_target(now).is_some()
    }
}

#[derive(Clone, Debug)]
pub struct DragProxyContent {
    pub hud_spec: unbound_widgets::DragFeedbackHudSpec,
    pub preview_snapshot: Option<Arc<unbound_widgets::DragSnapshotComposite>>,
    pub preview_shared_snapshot: Option<Arc<unbound_gpu::SharedSnapshotTexture>>,
    pub preview_texture_slot: Option<u32>,
    pub preview_size: Vec2,
    pub total_count: usize,
    pub corner_radius: f32,
    pub opacity: f32,
    pub layout: Option<unbound_widgets::DragCompositeLayout>,
}

impl PartialEq for DragProxyContent {
    fn eq(&self, other: &Self) -> bool {
        let shared_eq = match (
            &self.preview_shared_snapshot,
            &other.preview_shared_snapshot,
        ) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        self.hud_spec == other.hud_spec
            && self.preview_snapshot == other.preview_snapshot
            && shared_eq
            && self.preview_texture_slot == other.preview_texture_slot
            && self.preview_size == other.preview_size
            && self.total_count == other.total_count
            && self.corner_radius == other.corner_radius
            && self.opacity == other.opacity
            && self.layout == other.layout
    }
}

impl DragProxyContent {
    #[must_use]
    pub fn hud_only(hud_spec: unbound_widgets::DragFeedbackHudSpec) -> Self {
        Self {
            hud_spec,
            preview_snapshot: None,
            preview_shared_snapshot: None,
            preview_texture_slot: None,
            preview_size: Vec2::ZERO,
            total_count: 1,
            corner_radius: 0.0,
            opacity: 0.94,
            layout: None,
        }
    }

    #[must_use]
    pub fn with_snapshot(
        hud_spec: unbound_widgets::DragFeedbackHudSpec,
        snapshot: Arc<unbound_widgets::DragSnapshotComposite>,
        total_count: usize,
    ) -> Self {
        let preview_size = snapshot.content_size;
        Self {
            hud_spec,
            preview_snapshot: Some(snapshot),
            preview_shared_snapshot: None,
            preview_texture_slot: None,
            preview_size,
            total_count,
            corner_radius: 0.0,
            opacity: 0.94,
            layout: None,
        }
    }

    #[must_use]
    pub fn with_shared_snapshot(
        hud_spec: unbound_widgets::DragFeedbackHudSpec,
        snapshot: Arc<unbound_gpu::SharedSnapshotTexture>,
        total_count: usize,
    ) -> Self {
        let logical = snapshot.logical_size();
        let preview_size = Vec2::new(logical[0].max(1.0), logical[1].max(1.0));
        Self {
            hud_spec,
            preview_snapshot: None,
            preview_shared_snapshot: Some(snapshot),
            preview_texture_slot: None,
            preview_size,
            total_count,
            corner_radius: 0.0,
            opacity: 0.94,
            layout: None,
        }
    }

    #[must_use]
    pub fn with_texture_slot(
        hud_spec: unbound_widgets::DragFeedbackHudSpec,
        tex_slot: u32,
        preview_size: Vec2,
        total_count: usize,
    ) -> Self {
        Self {
            hud_spec,
            preview_snapshot: None,
            preview_shared_snapshot: None,
            preview_texture_slot: Some(tex_slot),
            preview_size,
            total_count,
            corner_radius: 0.0,
            opacity: 0.94,
            layout: None,
        }
    }

    #[must_use]
    pub fn with_layout(mut self, layout: unbound_widgets::DragCompositeLayout) -> Self {
        self.layout = Some(layout);
        self
    }

    #[must_use]
    pub const fn with_total_count(mut self, total_count: usize) -> Self {
        self.total_count = total_count;
        self
    }

    #[must_use]
    pub const fn with_corner_radius(mut self, corner_radius: f32) -> Self {
        self.corner_radius = corner_radius;
        self
    }

    #[must_use]
    pub const fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum WindowCommand {
    StartDrag,
    Minimize,
    ToggleMaximize,
    RequestClose,
    Close,
    ExitApp,
    ShowSystemMenu {
        pos: Option<(f32, f32)>,
    },
    BeginExternalFileDrag(unbound_platform::OutboundFileDragRequest),
    BeginExternalDrag(unbound_platform::OutboundDragRequest),
    SyncNativePopup {
        id: u64,
        config: unbound_platform::PopupWindowConfig,
    },
    CloseNativePopup {
        id: u64,
    },
    SetThrottlePolicy(unbound_platform::RenderThrottlePolicy),
    OpenWindow(unbound_platform::WindowConfig),
    CloseWindow(unbound_platform::WindowId),
    SetImeCursorArea {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    SetVisible(bool),
    HideAfterCleanPresent,
    ActivateForeground,
    SetOuterPosition {
        x: i32,
        y: i32,
    },
    SetInnerSize {
        width: u32,
        height: u32,
    },
    SetOuterRect(unbound_platform::ScreenRect),
    SetMinSize(Option<(u32, u32)>),
    SetMaxSize(Option<(u32, u32)>),
    SetMaximized {
        maximized: bool,
        normal_bounds: Option<unbound_platform::ScreenRect>,
    },
    SetAlwaysOnTop(bool),
    SetWindowRegion(Option<WindowRegion>),
    SetFullscreen(bool),
    SetWindowFullscreen {
        id: unbound_platform::WindowId,
        fullscreen: bool,
    },
    SetTaskbarProgress {
        completed: u64,
        total: u64,
        state: unbound_platform::TaskbarProgressState,
    },
    OpenFloatingWindow {
        config: unbound_platform::WindowConfig,
        placement: Option<unbound_platform::FloatingPlacementStrategy>,
    },
    OpenFloatingWindowWithTag {
        config: unbound_platform::WindowConfig,
        placement: Option<unbound_platform::FloatingPlacementStrategy>,
        tag: u64,
    },
    UpdateFloatingPolicy {
        id: unbound_platform::WindowId,
        policy: unbound_platform::FloatingWindowPolicy,
    },
    SetWindowVisibleNoActivate {
        id: unbound_platform::WindowId,
        visible: bool,
    },
    SetWindowAlwaysOnTop {
        id: unbound_platform::WindowId,
        topmost: bool,
    },
    SetWindowClickThrough {
        id: unbound_platform::WindowId,
        click_through: bool,
    },
    SetWindowOuterRect {
        id: unbound_platform::WindowId,
        rect: unbound_platform::ScreenRect,
    },
    SnapFloatingWindow {
        id: unbound_platform::WindowId,
        desired: unbound_platform::ScreenRect,
        snap_threshold: i32,
    },
    CloseFloatingWindow(unbound_platform::WindowId),
    SyncDragProxyGhost {
        title: String,
        screen_rect: unbound_platform::ScreenRect,
        visible: bool,
    },
    SyncDragProxyComposite {
        title: String,
        screen_rect: unbound_platform::ScreenRect,
        visible: bool,
        content: DragProxyContent,
    },
    CloseDragProxyGhost,
    SetTargetOuterPosition {
        target: unbound_platform::WindowId,
        x: i32,
        y: i32,
    },
    SetTargetVisible {
        target: unbound_platform::WindowId,
        visible: bool,
    },
    SetTargetVisualStealth {
        target: unbound_platform::WindowId,
        stealth: bool,
    },
    SetTargetVisualOpacity {
        target: unbound_platform::WindowId,
        opacity: f32,
    },
    SetTargetClickThrough {
        target: unbound_platform::WindowId,
        click_through: bool,
    },
    ActivateTargetWindow {
        target: unbound_platform::WindowId,
    },
    MinimizeAfterCleanPresent,
    HideAfterImmediateCloak,
    HideTargetAfterImmediateCloak {
        target: unbound_platform::WindowId,
    },
    SetContentShieldPolicy(unbound_platform::WindowContentShieldPolicy),
    SetContentShieldActive {
        active: bool,
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
    },
    SetContentShieldIconicSpec(unbound_platform::IconicPlaceholderSpec),
    SetTargetContentShieldPolicy {
        target: unbound_platform::WindowId,
        policy: unbound_platform::WindowContentShieldPolicy,
    },
    SetTargetContentShieldActive {
        target: unbound_platform::WindowId,
        active: bool,
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
    },
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct TitleBarBinding {
    pub(crate) minimize_id: u64,
    pub(crate) maximize_id: u64,
    pub(crate) close_id: u64,
    pub(crate) software_drag: bool,
    pub z_order: i32,
    pub seq: u64,
    pub height: f32,
    pub caption_buttons_width: f32,
}

#[must_use]
pub(crate) fn compute_title_bar_safe_insets(
    height: f32,
    caption_buttons_width: f32,
    direction: LayoutDirection,
) -> Edges {
    let top = if height.is_finite() && height > 0.0 {
        height
    } else {
        0.0
    };
    let caption_w = if caption_buttons_width.is_finite() && caption_buttons_width > 0.0 {
        caption_buttons_width
    } else {
        0.0
    };
    if top <= 0.0 && caption_w <= 0.0 {
        return Edges::ZERO;
    }
    match direction {
        LayoutDirection::Ltr => Edges::ltrb(0.0, top, caption_w, 0.0),
        LayoutDirection::Rtl => Edges::ltrb(caption_w, top, 0.0, 0.0),
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Propagation {
    #[default]
    Bubble,
    Stop,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct EventOutcome {
    pub dirty: DirtyFlags,
    pub propagation: Propagation,
}

impl EventOutcome {
    #[must_use]
    pub const fn new(dirty: DirtyFlags) -> Self {
        Self {
            dirty,
            propagation: Propagation::Bubble,
        }
    }

    #[must_use]
    pub const fn stopping(dirty: DirtyFlags) -> Self {
        Self {
            dirty,
            propagation: Propagation::Stop,
        }
    }

    #[must_use]
    pub const fn stop(self) -> Self {
        Self {
            dirty: self.dirty,
            propagation: Propagation::Stop,
        }
    }
}

pub(crate) const MAX_BUBBLE_DEPTH: usize = 256;

pub(crate) struct BubbleTrace {
    pub(crate) kind: &'static str,
    pub(crate) path: Vec<u64>,
    pub(crate) stopped_at: Option<u64>,
    pub(crate) record: bool,
}

impl BubbleTrace {
    pub(crate) fn new(kind: &'static str, record: bool) -> Self {
        Self {
            kind,
            path: Vec::new(),
            stopped_at: None,
            record,
        }
    }

    pub(crate) fn visit(&mut self, node: u64) {
        if self.record {
            self.path.push(node);
        }
    }

    pub(crate) fn stop(&mut self, node: u64) {
        self.stopped_at = Some(node);
    }

    pub(crate) fn finish(self, inspector: &mut Inspector) {
        if self.record {
            inspector.record_event(EventTrace {
                kind: self.kind,
                path: self.path,
                stopped_at: self.stopped_at,
            });
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CustomViewportFrameEntry {
    pub viewport_id: unbound_gpu::ViewportId,
    pub logical_rect: Rect,
    pub physical_size: Option<(u32, u32)>,
    pub render_scale: f32,
    pub effective_scale: f32,
    pub fallback_external_texture: Option<ExternalTextureHandle>,
}

#[derive(Clone)]
pub(crate) enum ViewportPassOp {
    RegisterFactory {
        id: unbound_gpu::ViewportId,
        factory: std::sync::Arc<dyn Fn() -> Box<dyn unbound_gpu::CustomViewportPass> + Send + Sync>,
    },
    Unregister {
        id: unbound_gpu::ViewportId,
    },
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum CpuRedrawTier {
    #[default]
    Skipped,
    Tier2DirectPatch,
    Tier1ZeroLayout,
    FullRebuild,
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct RetainedAnimSlot {
    pub(crate) key: u64,
    pub(crate) rect: Rect,
    pub(crate) control_state: ControlState,
    pub(crate) z_base: u16,
    pub(crate) prim_range: (usize, usize),
    pub(crate) payload_range: (usize, usize),
    pub(crate) clip_idx: u32,
    pub(crate) transform_idx: u32,
    pub(crate) active_opacity: f32,
    pub(crate) z_guard: Option<(u16, unbound_abi::LayerTier)>,
}

#[derive(Clone, Debug)]
pub struct FrameReport {
    pub diff: SceneDiff,
    pub damage_rect: Option<unbound_gpu::damage::DamageRect>,
    pub cpu_redraw_tier: CpuRedrawTier,
    pub dirty: DirtyFlags,
    pub primitives: usize,
    pub bytes: u32,
    pub aux_changed: bool,
    pub backdrops: Vec<BackdropRequest>,
    pub atlas_uploads: Vec<AtlasUpload>,
    pub external_texture_ops: Vec<ExternalTextureOp>,
    pub managed_external_texture_ops: Vec<ManagedExternalTextureOp>,
    pub video_surface_ops: Vec<VideoSurfaceOp>,
    pub texture_blurs: Vec<TextureBlurRequest>,
    pub video_frame_upload_count: u64,
    pub video_frame_dropped_count: u64,
    pub active_video_surfaces: usize,
    pub video_vram_bytes: u64,
    pub video_eviction_count: u64,
    pub video_upload_tier: VideoUploadTier,
    pub custom_viewports: Vec<CustomViewportFrameEntry>,
    pub active_custom_viewports: usize,
    pub viewport_pass_dispatches: u32,
    pub viewport_resize_count: u32,
    pub bc7_active_pages: usize,
    pub bc7_vram_bytes: u64,
    pub bc7_uploads_this_frame: usize,
    pub bc7_pending_uploads: usize,
    pub bc7_eviction_count: u64,
    pub bc7_fallback_active: bool,
    pub bc7_ops: Vec<Bc7GpuOp>,
    pub tile_atlas_ops: Vec<TileAtlasOp>,
}

impl FrameReport {
    #[must_use]
    pub fn custom_viewports(&self) -> &[CustomViewportFrameEntry] {
        &self.custom_viewports
    }

    #[must_use]
    pub fn empty() -> Self {
        Self {
            diff: SceneDiff::Identical,
            damage_rect: Some(unbound_gpu::damage::DamageRect::EMPTY),
            cpu_redraw_tier: CpuRedrawTier::Skipped,
            dirty: DirtyFlags::NONE,
            primitives: 0,
            bytes: 0,
            aux_changed: false,
            backdrops: Vec::new(),
            atlas_uploads: Vec::new(),
            external_texture_ops: Vec::new(),
            managed_external_texture_ops: Vec::new(),
            video_surface_ops: Vec::new(),
            texture_blurs: Vec::new(),
            video_frame_upload_count: 0,
            video_frame_dropped_count: 0,
            active_video_surfaces: 0,
            video_vram_bytes: 0,
            video_eviction_count: 0,
            video_upload_tier: VideoUploadTier::HeadlessStub,
            custom_viewports: Vec::new(),
            active_custom_viewports: 0,
            viewport_pass_dispatches: 0,
            viewport_resize_count: 0,
            bc7_active_pages: 0,
            bc7_vram_bytes: 0,
            bc7_uploads_this_frame: 0,
            bc7_pending_uploads: 0,
            bc7_eviction_count: 0,
            bc7_fallback_active: false,
            bc7_ops: Vec::new(),
            tile_atlas_ops: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ActiveContextMenuSliderMeta {
    pub(crate) track_rect: Rect,
    pub(crate) spec: unbound_widgets::MenuSliderSpec,
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct ActiveFlyoutResizeDrag {
    pub(crate) moved: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ActiveContextMenuSliderDrag {
    pub(crate) menu_owner_key: u64,
    pub(crate) path: Vec<usize>,
    pub(crate) track_rect: Rect,
    pub(crate) spec: unbound_widgets::MenuSliderSpec,
    pub(crate) last_value: f32,
}

pub(crate) struct ActiveContextMenuQuickActionMeta {
    pub(crate) enabled: bool,
    pub(crate) id: unbound_widgets::MenuItemId,
    pub(crate) tooltip: Option<String>,
    pub(crate) rect: Rect,
}

pub(crate) struct ActiveContextMenuItemMeta {
    pub(crate) selectable: bool,
    pub(crate) has_submenu: bool,
    pub(crate) keep_open: bool,
    pub(crate) needs_lazy_load: bool,
    pub(crate) id: Option<unbound_widgets::MenuItemId>,
    pub(crate) tooltip: Option<String>,
    pub(crate) rect: Rect,
    pub(crate) slider: Option<ActiveContextMenuSliderMeta>,
}

pub(crate) struct ActiveContextMenuLevel {
    pub(crate) panel_key: u64,
    pub(crate) path: Vec<usize>,
    pub(crate) rect: Rect,
    pub(crate) highlighted: Option<usize>,
    pub(crate) items: Vec<ActiveContextMenuItemMeta>,
}

pub(crate) const BUILTIN_TEXT_CONTEXT_MENU_KEY: u64 = 0x5E1E_C7ED_C097_E470;

#[derive(Clone, Debug)]
pub(crate) struct BuiltinTextContextMenu {
    pub(crate) target_key: u64,
    pub(crate) anchor: Vec2,
    pub(crate) mode: text_copy_fallback::BuiltinTextContextMenuMode,
    pub(crate) copy_payload: Option<String>,
}

pub(crate) struct ActiveContextMenu {
    pub(crate) owner_key: u64,
    pub(crate) session_token: unbound_widgets::SessionToken,
    pub(crate) root_panel_key: u64,
    pub(crate) desc: unbound_widgets::MenuDesc,
    pub(crate) quick_actions: Vec<ActiveContextMenuQuickActionMeta>,
    pub(crate) open_submenu_path: Vec<usize>,
    pub(crate) levels: Vec<ActiveContextMenuLevel>,
    pub(crate) screenshot_item_index: Option<usize>,
    pub(crate) inspect_item_index: Option<usize>,
    pub(crate) inspect_origin: Vec2,
    pub(crate) has_footer_popover: bool,
    pub(crate) footer_popover: unbound_widgets::NestedHoverPopoverState,
}

pub(crate) type KeymapOverridesCallback = Box<dyn FnMut(&KeymapOverrides)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AutoScrollMode {
    PendingMiddleDown,
    HoldDrag,
    ClickLocked,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct AutoScrollSession {
    pub(crate) scroll_key: u64,
    pub(crate) anchor: Vec2,
    pub(crate) pointer: Vec2,
    pub(crate) axes: unbound_widgets::AutoScrollAxes,
    pub(crate) mode: AutoScrollMode,
    pub(crate) direction: unbound_widgets::AutoScrollDirection,
}

pub(crate) fn runtime_command_registry_for_host(
    caps: &crate::host_capabilities::HostCapabilities,
) -> CommandRegistry {
    let mut registry = CommandRegistry::with_builtin_widget_context();
    if caps.desktop_commands {
        registry.register_builtin_desktop_shell();
        if !caps.scale_osd {
            let _ = registry.unregister(&CommandId::new(
                unbound_input::builtin_commands::VIEW_ZOOM_IN,
            ));
            let _ = registry.unregister(&CommandId::new(
                unbound_input::builtin_commands::VIEW_ZOOM_OUT,
            ));
            let _ = registry.unregister(&CommandId::new(
                unbound_input::builtin_commands::VIEW_ZOOM_RESET,
            ));
        }
    }
    if caps.devtools {
        registry.register(
            CommandMeta::new(
                "devtools.toggle_dock",
                "Toggle DevTools Dock Side",
                "Developer",
            )
            .with_source(CommandSource::Builtin)
            .with_keywords(&["devtools", "dock", "right", "bottom"]),
        );
        if caps.is_bare_surface() {
            registry.register(
                CommandMeta::new(
                    unbound_input::builtin_commands::DEVTOOLS_TOGGLE,
                    "Toggle DevTools",
                    "Developer",
                )
                .with_source(CommandSource::Builtin)
                .with_keywords(&["devtools", "inspector", "debug"])
                .with_default_binding(unbound_input::DefaultBinding::press(
                    unbound_input::InputChord::character('i')
                        .with_ctrl()
                        .with_shift(),
                )),
            );
            registry.register(
                CommandMeta::new(
                    unbound_input::builtin_commands::DEVTOOLS_PICK_NODE,
                    "Pick Element",
                    "Developer",
                )
                .with_source(CommandSource::Builtin)
                .with_keywords(&["devtools", "picker", "inspect", "element"])
                .with_default_binding(unbound_input::DefaultBinding::press(
                    unbound_input::InputChord::character('c')
                        .with_ctrl()
                        .with_shift(),
                )),
            );
        } else if !caps.desktop_commands {
            registry.register(
                CommandMeta::new(
                    unbound_input::builtin_commands::DEVTOOLS_TOGGLE,
                    "Toggle DevTools",
                    "Developer",
                )
                .with_source(CommandSource::Builtin)
                .with_keywords(&["devtools", "inspector", "debug"])
                .with_default_binding(unbound_input::DefaultBinding::press(
                    unbound_input::InputChord::function(12),
                ))
                .with_default_binding(unbound_input::DefaultBinding::press(
                    unbound_input::InputChord::character('i')
                        .with_ctrl()
                        .with_shift(),
                )),
            );
            registry.register(
                CommandMeta::new(
                    unbound_input::builtin_commands::DEVTOOLS_PICK_NODE,
                    "Pick Element",
                    "Developer",
                )
                .with_source(CommandSource::Builtin)
                .with_keywords(&["devtools", "picker", "inspect", "element"])
                .with_default_binding(unbound_input::DefaultBinding::press(
                    unbound_input::InputChord::character('c')
                        .with_ctrl()
                        .with_shift(),
                )),
            );
        }
    } else {
        let _ = registry.unregister(&CommandId::new(
            unbound_input::builtin_commands::DEVTOOLS_TOGGLE,
        ));
        let _ = registry.unregister(&CommandId::new(
            unbound_input::builtin_commands::DEVTOOLS_PICK_NODE,
        ));
        let _ = registry.unregister(&CommandId::new("devtools.toggle_dock"));
    }
    if caps.perf_overlay {
        if !caps.desktop_commands {
            registry.register(
                CommandMeta::new(
                    unbound_input::builtin_commands::PERF_MONITOR_TOGGLE,
                    "Toggle Performance Monitor",
                    "Developer",
                )
                .with_source(CommandSource::Builtin)
                .with_keywords(&["performance", "fps", "monitor", "hud"])
                .with_default_binding(unbound_input::DefaultBinding::press(
                    unbound_input::InputChord::character('o')
                        .with_ctrl()
                        .with_shift(),
                )),
            );
        }
    } else {
        let _ = registry.unregister(&CommandId::new(
            unbound_input::builtin_commands::PERF_MONITOR_TOGGLE,
        ));
    }
    registry
}

pub(crate) fn build_passthrough_shortcut_engine(
    registry: &CommandRegistry,
    overrides: &KeymapOverrides,
) -> ShortcutEngine<CommandId> {
    registry.build_engine_filtered(overrides, |meta| {
        CommandRegistry::builtin_group_of(meta.id.as_str())
            != Some(unbound_input::BuiltinCommandGroup::DesktopShell)
            && meta.id.as_str() != "devtools.toggle_dock"
    })
}

#[derive(Clone, Debug, Default)]
pub struct DevToolsUndockedFrame {
    pub primitives: Vec<GpuPrimitiveInstance>,
    pub payloads: Vec<GpuPayload>,
    pub clips: Vec<GpuClipNode>,
    pub atlas_uploads: Vec<AtlasUpload>,
    pub vram_preview_binding: Option<unbound_devtools::VramPreviewBinding>,
    pub vram_preview_primitive_index: Option<usize>,
    pub inspector_params: Vec<unbound_gpu::GpuInspectorParams>,
    pub preview_slots: [Option<unbound_gpu::PreviewSlotBinding>; 2],
    pub preview_primitive_indices: [Option<usize>; 2],
}

pub(crate) type BlurPrimitiveTarget = (
    usize,
    unbound_gpu::TextureBlurSourceKey,
    Option<([f32; 2], [f32; 2])>,
);

pub(crate) struct ActiveVramReadback {
    pub(crate) job: unbound_gpu::TextureReadbackJob,
    pub(crate) output_path: std::path::PathBuf,
    pub(crate) started_at: std::time::Instant,
}

pub(crate) struct ActiveVramEncodeTask {
    pub(crate) started_at: std::time::Instant,
    pub(crate) rx: Receiver<Result<std::path::PathBuf, String>>,
}

pub(crate) const NATIVE_POPUP_ANCHOR_SUPPRESS_WINDOW_SEC: f64 = 0.25;

pub(crate) const AUTO_SCROLL_MAX_DT: f32 = 0.10;

pub(crate) fn clamp_auto_scroll_dt(dt: f32) -> f32 {
    if dt.is_finite() {
        dt.clamp(0.0, AUTO_SCROLL_MAX_DT)
    } else {
        0.0
    }
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct NativePopupAnchorSuppress {
    pub(crate) geometry_anchor: Option<u64>,
    pub(crate) lifecycle_anchor: Option<u64>,
    pub(crate) dismissed_at: f64,
}

pub struct BeforeRenderContext<'a, A: Application> {
    pub(crate) runtime: &'a mut AppRuntime<A>,
    pub(crate) has_gpu_renderer: bool,
}

impl<'a, A: Application> BeforeRenderContext<'a, A> {
    pub(crate) fn new(runtime: &'a mut AppRuntime<A>, has_gpu_renderer: bool) -> Self {
        Self {
            runtime,
            has_gpu_renderer,
        }
    }

    #[must_use]
    pub fn runtime(&self) -> &AppRuntime<A> {
        self.runtime
    }

    pub fn runtime_mut(&mut self) -> &mut AppRuntime<A> {
        self.runtime
    }

    #[must_use]
    pub const fn has_gpu_renderer(&self) -> bool {
        self.has_gpu_renderer
    }

    pub fn request_post_frame_roi_capture(&mut self, ticket: PostFrameRoiCaptureTicket) -> bool {
        if !self.has_gpu_renderer {
            return false;
        }
        self.runtime.request_post_frame_roi_capture(ticket);
        true
    }

    pub fn set_active_preview_capture_targets(
        &mut self,
        targets: impl IntoIterator<Item = ActivePreviewCaptureTarget>,
    ) {
        self.runtime.set_active_preview_capture_targets(targets);
    }

    pub fn set_active_preview_capture_target(
        &mut self,
        target: Option<ActivePreviewCaptureTarget>,
    ) {
        self.runtime.set_active_preview_capture_target(target);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PointerGestureAbsorption {
    pub(crate) active_widget: Option<(u64, PointerButton)>,
    pub(crate) widget_drag_end: bool,
    pub(crate) widget_click: bool,
    pub(crate) widget_double_click: bool,
    pub(crate) popup_resize_click: bool,
    pub(crate) context_menu_slider_click: bool,
    pub(crate) scrollbar_click: bool,
    pub(crate) scrollbar_double_click: bool,
    pub(crate) next_double_click: bool,
}

impl PointerGestureAbsorption {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn on_pointer_down(&mut self, button: PointerButton) {
        let replaces_active = matches!(button, PointerButton::Left | PointerButton::Middle)
            || self.active_widget.is_some_and(|(_, btn)| btn == button);
        if replaces_active {
            self.active_widget = None;
            self.widget_drag_end = false;
            self.widget_click = false;
            self.widget_double_click = false;
        }
        if button == PointerButton::Left {
            self.popup_resize_click = false;
            self.context_menu_slider_click = false;
            self.scrollbar_click = false;
            self.scrollbar_double_click = false;
            self.next_double_click = false;
        }
    }

    fn begin_widget(&mut self, owner_key: u64, button: PointerButton) {
        let primary_already_active = self.active_widget.is_some_and(|(_, active_btn)| {
            matches!(active_btn, PointerButton::Left | PointerButton::Middle)
        });
        if primary_already_active && !matches!(button, PointerButton::Left | PointerButton::Middle)
        {
            return;
        }
        self.active_widget = Some((owner_key, button));
        self.widget_drag_end = false;
        self.widget_click = false;
        self.widget_double_click = false;
    }

    const fn is_active(&self) -> bool {
        self.active_widget.is_some()
    }

    const fn active_widget_owner(&self) -> Option<u64> {
        match self.active_widget {
            Some((owner, _)) => Some(owner),
            None => None,
        }
    }

    fn active_widget_for_button(&self, button: PointerButton) -> Option<u64> {
        self.active_widget
            .and_then(|(owner, active_btn)| (active_btn == button).then_some(owner))
    }

    fn finish_widget_up(&mut self, button: PointerButton) -> Option<u64> {
        let (owner, active_btn) = self.active_widget?;
        if active_btn != button {
            return None;
        }
        self.active_widget = None;
        self.widget_drag_end = true;
        self.widget_click = true;
        self.widget_double_click = true;
        Some(owner)
    }

    fn finish_pointer_up_cycle(&mut self, button: PointerButton) {
        if self.active_widget.is_some_and(|(_, btn)| btn == button) {
            self.active_widget = None;
        }
        self.widget_drag_end = false;
        self.widget_click = false;
        self.widget_double_click = false;
    }

    fn take_widget_drag_end(&mut self) -> bool {
        core::mem::take(&mut self.widget_drag_end)
    }

    fn take_widget_click(&mut self) -> bool {
        core::mem::take(&mut self.widget_click)
    }

    fn suppress_popup_resize(&mut self, also_double_click: bool) {
        self.popup_resize_click = true;
        if also_double_click {
            self.next_double_click = true;
        }
    }

    fn clear_popup_resize(&mut self) {
        self.popup_resize_click = false;
    }

    fn take_popup_resize_click(&mut self) -> bool {
        core::mem::take(&mut self.popup_resize_click)
    }

    fn suppress_context_menu_slider(&mut self) {
        self.context_menu_slider_click = true;
        self.next_double_click = true;
    }

    fn clear_context_menu_slider(&mut self) {
        self.context_menu_slider_click = false;
    }

    fn take_context_menu_slider_click(&mut self) -> bool {
        if core::mem::take(&mut self.context_menu_slider_click) {
            self.next_double_click = true;
            true
        } else {
            false
        }
    }

    fn suppress_scrollbar(&mut self) {
        self.scrollbar_click = true;
        self.scrollbar_double_click = true;
    }

    const fn is_scrollbar_click_suppressed(&self) -> bool {
        self.scrollbar_click
    }

    fn clear_scrollbar_click(&mut self) {
        self.scrollbar_click = false;
    }

    fn take_scrollbar_click(&mut self) -> bool {
        if core::mem::take(&mut self.scrollbar_click) {
            self.scrollbar_double_click = true;
            true
        } else {
            false
        }
    }

    fn suppress_double_click(&mut self) {
        self.next_double_click = true;
    }

    fn take_double_click_suppression(&mut self) -> bool {
        let widget = core::mem::take(&mut self.widget_double_click);
        let scrollbar = core::mem::take(&mut self.scrollbar_double_click);
        let next = core::mem::take(&mut self.next_double_click);
        widget || scrollbar || next
    }
}

pub struct AppRuntime<A: Application> {
    pub(crate) app: A,
    pub(crate) state: Box<A::State>,
    pub(crate) ctx: AppContext,
    pub(crate) router: Router,
    pub(crate) focus: FocusManager,
    pub(crate) pending_focus_request: Option<(u64, FocusCause)>,
    pub(crate) pressed_key_session: Option<keyboard_dispatch::PressedKeySession>,
    pub(crate) last_active_modal_scope: Option<ScopeId>,
    pub(crate) pending_bring_into_view: Option<keyboard_dispatch::BringIntoViewRequest>,
    pub(crate) last_projected_active_descendant: Option<(u64, u64)>,
    pub(crate) enter_key_held: bool,
    pub(crate) enter_key_suppressed_until_release: bool,
    pub(crate) context_menu_runtime_states: FxHashMap<u64, unbound_widgets::ContextMenuState>,
    pub(crate) collector: SceneCollector,
    pub(crate) prev_frame_snapshot_source: unbound_widgets::SceneSnapshotSource,
    pub(crate) previous_primitives: Vec<GpuPrimitiveInstance>,
    pub(crate) previous_payloads: Vec<GpuPayload>,
    pub(crate) previous_inspector_params: Vec<unbound_gpu::GpuInspectorParams>,
    pub(crate) compare_diff_params: Vec<unbound_gpu::GpuCompareDiffParams>,
    pub(crate) previous_compare_diff_params: Vec<unbound_gpu::GpuCompareDiffParams>,
    pub(crate) previous_transforms: Vec<GpuTransform>,
    pub(crate) previous_clips: Vec<GpuClipNode>,
    pub(crate) diff: SceneDiff,
    pub(crate) dirty: DirtyFlags,
    pub(crate) backdrops: Vec<BackdropRequest>,
    pub(crate) time: f64,
    pub(crate) pending_wall_clock_advance: f64,
    pub(crate) frame_count: u64,
    pub(crate) scene_revision: u64,
    pub(crate) deferred_atlas_uploads: Vec<AtlasUpload>,
    pub(crate) deferred_external_texture_ops: Vec<ExternalTextureOp>,
    pub(crate) deferred_managed_external_texture_ops: Vec<ManagedExternalTextureOp>,
    pub(crate) deferred_bc7_ops: Vec<Bc7GpuOp>,
    pub(crate) deferred_tile_atlas_ops: Vec<TileAtlasOp>,
    pub(crate) deferred_scene_upload_whole: bool,
    pub(crate) deferred_aux_changed: bool,
    pub(crate) pending_viewport_pass_ops: Vec<ViewportPassOp>,
    pub(crate) force_rebuild: bool,
    pub(crate) world: UiWorld,
    pub(crate) layout: LayoutEngine,
    pub(crate) text_engine: TextEngine,
    pub(crate) glyph_cache: GlyphCache,
    pub(crate) icon_atlas: unbound_icons::IconAtlas,
    pub(crate) asset_hub: AssetHub,
    pub(crate) snapshot_cache_pool: Option<WindowSnapshotPoolBinding>,
    pub(crate) active_preview_scheduler: ActivePreviewCaptureScheduler,
    pub(crate) active_preview_capture_targets: Vec<ActivePreviewCaptureTarget>,
    pub(crate) preview_targets_stale_this_frame: bool,
    pub(crate) active_preview_custom_viewport_epoch: u64,
    pub(crate) snapshot_theme_generation: u64,
    pub(crate) snapshot_last_viewport_bucket: Option<(u32, u32)>,
    pub(crate) snapshot_last_dpi_bucket: Option<u32>,
    pub(crate) snapshot_pool_last_observed_purge_epoch: u64,
    pub(crate) snapshot_pool_last_observed_effective_budget: usize,
    pub(crate) snapshot_pool_suppress_auto_capture_this_frame: bool,
    pub(crate) pending_post_frame_roi_capture: Option<PostFrameRoiCaptureTicket>,
    pub(crate) completed_post_frame_roi_capture: Option<(
        PostFrameRoiCaptureTicket,
        unbound_gpu::PostFrameRoiCaptureResult,
    )>,
    pub(crate) pending: Vec<PendingWidget>,
    pub(crate) mounted_widgets: FxHashMap<u64, (Rect, Arc<dyn ErasedUiWidget>)>,
    pub(crate) active_tick_widgets: Vec<u64>,
    pub(crate) retained_anim_slots: Vec<RetainedAnimSlot>,
    pub(crate) only_builtin_anim_dirty: bool,
    pub(crate) last_frame_ran_layout: bool,
    pub(crate) last_overlay_audit: crate::testing::OverlayStackAudit,
    pub(crate) last_damage_rect: Option<unbound_gpu::damage::DamageRect>,
    pub(crate) last_cpu_redraw_tier: CpuRedrawTier,
    pub(crate) tier1_zero_layout_frames: u64,
    pub(crate) tier2_direct_patch_frames: u64,
    pub(crate) tier2_fallback_count: u64,
    pub(crate) hit_router_skipped_frames: u64,
    pub(crate) last_tick_keep_animating: bool,
    pub(crate) last_tick_app_animating: bool,
    pub(crate) focusable_containers: FxHashSet<u64>,
    pub(crate) sub_widget_rects: FxHashMap<u64, (Rect, u64)>,
    pub(crate) layout_revision: u64,
    pub(crate) last_hovered_widget: Option<u64>,
    pub(crate) local_hover: LocalHoverState,
    pub(crate) widget_state: Rc<RefCell<WidgetStateStore>>,
    pub(crate) timers: TimerQueue,
    pub(crate) async_rx: Receiver<AppEvent>,
    pub(crate) scope_shortcut_contexts: FxHashMap<ScopeId, String>,
    pub(crate) pointer_target_contexts: FxHashMap<u64, PointerTargetContext>,
    pub(crate) locked_pointer_target: Option<(PointerButton, PointerTargetContext)>,
    pub(crate) shortcut_consumed_pointer_button: Option<PointerButton>,
    pub(crate) active_pointer_down_button: Option<PointerButton>,
    pub(crate) key_context: Option<String>,
    pub(crate) command_registry: CommandRegistry,
    pub(crate) keymap_overrides: KeymapOverrides,
    pub(crate) shortcut_engine: ShortcutEngine<CommandId>,
    pub(crate) passthrough_shortcut_engine: ShortcutEngine<CommandId>,
    pub(crate) input_passthrough_nodes: FxHashSet<u64>,
    pub(crate) input_passthrough_rects: Vec<Rect>,
    pub(crate) shortcut_context_stack: ShortcutContextStack,
    pub(crate) on_keymap_override_changed: Option<KeymapOverridesCallback>,
    pub(crate) last_focused: Option<u64>,
    pub(crate) inspector: Inspector,
    pub(crate) console_subscription: Option<crate::console_capture::ConsoleSubscriptionGuard>,
    pub(crate) last_observed_console_revision: u64,
    pub(crate) devtools_policy: unbound_devtools::DevToolsPolicy,
    pub(crate) context_menu_screenshot_policy: ContextMenuScreenshotPolicy,
    pub(crate) last_right_click_pos: Option<Vec2>,
    pub(crate) devtools_top_inset_override: Option<f32>,
    pub(crate) full_viewport: Vec2,
    pub(crate) last_devtools_content_viewport: Rect,
    pub(crate) devtools_undocked_router: Router,
    pub(crate) devtools_undocked_focus: FocusManager,
    pub(crate) devtools_undocked_focus_tree: unbound_input::FocusTree,
    pub(crate) devtools_undocked_semantics: unbound_a11y::Semantics,
    pub(crate) devtools_undocked_ime_preedit_active: bool,
    pub(crate) devtools_undocked_ime_preedit: String,
    pub(crate) devtools_undocked_focused_rect: Option<Rect>,
    pub(crate) devtools_docked_focused_rect: Option<Rect>,
    pub(crate) devtools_overlay_session: Option<devtools_input_host::DevToolsOverlaySession>,
    pub(crate) perf_monitor_return_focus: Option<unbound_input::FocusId>,
    pub(crate) devtools_undocked_pointer: Vec2,
    pub(crate) devtools_undocked_modifiers: Modifiers,
    pub(crate) devtools_undocked_viewport: Option<Vec2>,
    pub(crate) pending_devtools_window_drag: bool,
    pub(crate) devtools_pending_target_switch: Option<u64>,
    pub(crate) pending_docked_vram_preview: Option<(usize, unbound_devtools::VramPreviewBinding)>,
    pub(crate) pending_docked_preview_slots: [Option<(usize, unbound_gpu::PreviewSlotBinding)>; 2],
    pub(crate) last_bound_frame_preview_slots: [Option<u32>; 2],
    pub(crate) frame_pixel_history_cache:
        Option<(u64, [u32; 2], Vec<unbound_gpu::PixelHistoryEntry>)>,
    pub(crate) pending_frame_pixel_history: Option<(u64, [u32; 2])>,
    pub(crate) pending_frame_export: bool,
    pub(crate) pending_clipboard_screenshot: Option<PendingClipboardScreenshot>,
    pub(crate) last_clipboard_screenshot_feedback:
        Option<Result<(u32, u32), ClipboardScreenshotError>>,
    pub(crate) frame_last_canvas_click_ms: Option<u64>,
    pub(crate) pending_vram_export: Option<u64>,
    pub(crate) active_vram_readback: Option<ActiveVramReadback>,
    pub(crate) active_vram_encode_rx: Option<ActiveVramEncodeTask>,
    pub(crate) vram_export_dir: Option<std::path::PathBuf>,
    pub(crate) vram_pan_last_pos: Option<Vec2>,
    pub(crate) vram_pan_button: Option<PointerButton>,
    pub(crate) vram_last_canvas_click_ms: Option<u64>,
    pub(crate) vram_last_row_click: Option<(usize, u64)>,
    pub(crate) performance: PerformanceCollector,
    pub(crate) render_captures: RenderCaptureStore,
    pub(crate) mcp_live_diagnostic_mode: Option<unbound_gpu::DiagnosticViewMode>,
    pub(crate) host_primitive_count: usize,
    pub(crate) host_backdrop_count: usize,
    pub(crate) host_glyph_count: u32,
    pub(crate) last_host_offset: Vec2,
    pub(crate) last_frame_cpu_timing: CpuStageTiming,
    pub(crate) allocator_stats_provider: Option<Arc<dyn AllocatorStatsProvider>>,
    pub(crate) debug_sanitizers: bool,
    pub(crate) clear_alpha: f32,
    pub(crate) backdrop_intent: AppearanceIntent,
    pub(crate) backdrop_strength: f32,
    pub(crate) premultiplied_surface: bool,
    pub(crate) node_keys: FxHashMap<u64, NodeId>,
    pub(crate) last_frame_text_arena: text_copy_fallback::FrameTextArena,
    pub(crate) hit_owners: FxHashMap<u64, u64>,
    pub(crate) overlay_hit_owners: FxHashMap<u64, u64>,
    pub(crate) seen_keys: FxHashSet<u64>,
    pub(crate) vanished_nodes_scratch: Vec<(u64, NodeId)>,
    pub(crate) declared_children: FxHashMap<NodeId, Vec<NodeId>>,
    pub(crate) ephemeral_nodes: Vec<NodeId>,
    pub(crate) memo_cache: ViewMemoCache,
    pub(crate) last_layout_stats: LayoutStats,
    pub(crate) layout_initialized: bool,
    pub(crate) overlays: OverlayManager,
    pub(crate) window_content_overlay: WindowContentOverlayState,
    pub(crate) scroll_areas: Vec<unbound_widgets::ScrollableArea>,
    pub(crate) logical_viewports: Vec<LogicalViewportArea>,
    pub(crate) managed_scroll_area_persistence: FxHashMap<u64, unbound_widgets::ScrollPersistence>,
    pub(crate) active_settings_expanders: Rc<RefCell<Vec<u64>>>,
    pub(crate) active_panel_stacks: Rc<RefCell<Vec<u64>>>,
    pub(crate) animation_demand: Rc<RefCell<AnimationDemandTracker>>,
    pub(crate) active_content_animations: Rc<RefCell<ActiveContentAnimations>>,
    pub(crate) layout_transitions: crate::layout_transition::LayoutTransitionRuntime,
    pub(crate) overlay_motion: crate::overlay_motion::OverlayMotionRuntime,
    pub(crate) icon_motions: crate::icon_motion::IconMotionController,
    pub(crate) shimmer_phase: f32,
    pub(crate) spinner_phase: f32,
    pub(crate) scroll_persistence: ScrollPersistenceManager,
    pub(crate) popup_resize_session: PopupResizeSession,
    pub(crate) pending_resizable_modals: Vec<dialogs::PendingResizableModal>,
    pub(crate) registered_resizable_modals: Vec<dialogs::RegisteredResizableModal>,
    pub(crate) active_modal_resize_drag: bool,
    pub(crate) popup_resize_drag_moved: bool,
    pub(crate) pointer_gesture_absorption: PointerGestureAbsorption,
    pub(crate) auto_scroll: Option<AutoScrollSession>,
    pub(crate) auto_scroll_disabled: FxHashSet<u64>,
    pub(crate) edge_autoscroll: Option<EdgeAutoScrollLease>,
    pub(crate) drag_arbitrator: DragSessionArbitrator,
    pub(crate) drag_guard: unbound_workspace::DragGuardSession,
    pub(crate) global_drag_state: GlobalDragState,
    pub(crate) suppress_pointer_up_button: Option<PointerButton>,
    pub(crate) outbound_drag_active: bool,
    pub(crate) external_drag_hover_active: bool,
    pub(crate) external_drag_probe: external_drag_probe::ExternalDragProbeCoordinator,
    pub(crate) last_seen_external_drag_probe_gen: u64,
    pub(crate) managed_external_drag_hud_enabled: bool,
    pub(crate) managed_external_drag_hud: Option<external_drag_probe::ManagedExternalDragHudState>,
    pub(crate) active_managed_external_drag_hud_carrier: Option<DragHudCarrier>,
    pub(crate) drag_proxy_content: Option<DragProxyContent>,
    pub(crate) scrollbar_press_consumed: bool,
    pub(crate) last_pointer_down_stopped: bool,
    pub(crate) last_pointer_down_stopped_node: Option<u64>,
    pub(crate) last_click_consumed_target: Option<u64>,
    pub(crate) last_left_click_record: Option<input::LastLeftClickRecord>,
    pub(crate) last_pointer_down_target: Option<u64>,
    pub(crate) active_split_drag: Option<u64>,
    pub(crate) suppress_context_menu_on_up: bool,
    pub(crate) last_pointer_down_path: Vec<u64>,
    pub(crate) last_pointer_down_position: Option<Vec2>,
    pub(crate) last_pointer_down_isolated_owner: Option<u64>,
    pub(crate) title_bar_bindings: FxHashMap<u64, TitleBarBinding>,
    pub(crate) title_bar_binding_seq: u64,
    pub(crate) title_bar_slot_shields: FxHashSet<u64>,
    pub(crate) window_commands: Vec<WindowCommand>,
    pub(crate) app_exit_invoked: bool,
    pub(crate) last_effective_scale: f32,
    pub(crate) applied_cjk_family: Option<String>,
    pub(crate) applied_ui_font_family: Option<String>,
    pub(crate) applied_mono_font_family: Option<String>,
    pub(crate) applied_font_scale: f32,
    pub(crate) applied_surface_context: unbound_widgets::SurfaceContext,
    pub(crate) semantic_intents: FxHashMap<u64, SemanticIntent>,
    pub(crate) semantic_regions: Vec<(Option<NodeId>, SemanticRegion)>,
    pub(crate) form_bindings: FormBindingStore,
    pub(crate) bound_action_keys: FxHashSet<u64>,
    pub(crate) unhit_bound_action_keys: Vec<u64>,
    pub(crate) registered_selects: Vec<(u64, unbound_widgets::SelectDesc)>,
    pub(crate) active_select_popups: Vec<ActiveSelectPopup>,
    pub(crate) pending_select_commits: FxHashMap<u64, PendingSelectCommit>,
    pub(crate) select_controlled_rollback_count: u64,
    pub(crate) last_left_click_target: Option<u64>,
    pub(crate) active_address_bars: Vec<ActiveAddressBarOverlay>,
    pub(crate) registered_address_bar_overlays: FxHashSet<u64>,
    pub(crate) frame_address_bar_overlays: FxHashSet<u64>,
    pub(crate) active_search_boxes: Vec<ActiveSearchBoxOverlay>,
    pub(crate) address_bar_hover_popovers: FxHashMap<u64, unbound_widgets::NestedHoverPopoverState>,
    pub(crate) search_box_hover_popovers: FxHashMap<u64, unbound_widgets::NestedHoverPopoverState>,
    pub(crate) context_menu_hover_popovers:
        FxHashMap<u64, unbound_widgets::NestedHoverPopoverState>,
    pub(crate) context_menu_hover_sessions: FxHashMap<u64, unbound_widgets::SessionToken>,
    pub(crate) dismissed_select_popups: FxHashSet<u64>,
    pub(crate) active_context_menus: Vec<ActiveContextMenu>,
    pub(crate) builtin_text_context_menu: Option<BuiltinTextContextMenu>,
    pub(crate) active_context_menu_tooltip_overlay: Option<u64>,
    pub(crate) context_menu_submenu_paths: FxHashMap<u64, Vec<usize>>,
    pub(crate) active_context_menu_slider_drag: Option<ActiveContextMenuSliderDrag>,
    pub(crate) context_menu_lazy_dispatched: FxHashMap<
        u64,
        (
            unbound_widgets::SessionToken,
            FxHashSet<unbound_widgets::MenuItemId>,
        ),
    >,
    pub(crate) window_screen_origin: (i32, i32),
    pub(crate) last_moved_pos: Option<(i32, i32)>,
    pub(crate) window_owner_id: unbound_platform::WindowId,
    pub(crate) active_native_popups: FxHashMap<u64, unbound_platform::PopupWindowConfig>,
    pub(crate) exploded_view: crate::exploded_view::ExplodedViewState,
    pub(crate) exploded_raw_prim_tags: Vec<crate::exploded_view::RawLayerTag>,
    pub(crate) exploded_raw_canvas_tags: Vec<crate::exploded_view::RawLayerTag>,
    pub(crate) exploded_raw_region_tags: Vec<crate::exploded_view::RawLayerTag>,
    pub(crate) exploded_last_tree_click: Option<(u64, u64)>,
    pub(crate) detached_native_popup_overlays: FxHashSet<u64>,
    pub(crate) tooltip_pending_indices: FxHashSet<usize>,
    pub(crate) avoidance_session: crate::avoidance_session::AvoidanceSession,
    pub(crate) pending_frame_exclusion_zones: Vec<crate::flyout::FrameExclusionZoneDecl>,
    pub(crate) pending_avoidance_dt_sec: f32,
    pub(crate) has_active_avoidance_animations: bool,
    pub(crate) resize_settle_deadline_ms: Option<u64>,
    pub(crate) native_popup_dismiss_suppress: Option<NativePopupAnchorSuppress>,
    pub(crate) pending_flyout_placements: Vec<crate::flyout::PendingFlyoutPlacement>,
    pub(crate) pending_declarative_overlay_nodes: Vec<(u64, NodeId)>,
    pub(crate) active_resizable_flyouts: Vec<crate::flyout::ActiveResizableFlyout>,
    pub(crate) active_flyout_resize_drag: Option<ActiveFlyoutResizeDrag>,
    pub(crate) pending_flyout_auto_focus_scopes: Vec<(u64, ScopeId)>,
    pub(crate) flyout_subtree_relayout_count: usize,
    pub(crate) last_frame_split_z_tiers: usize,
    pub(crate) pending_backdrop_split_z: FxHashMap<u64, u16>,
    pub(crate) managed_tooltip: ManagedTooltipState,
    pub(crate) app_cursor_override: Option<CursorKind>,
    pub(crate) custom_viewport_slots: FxHashMap<unbound_gpu::ViewportId, u32>,
    pub(crate) custom_viewport_last_physical: FxHashMap<unbound_gpu::ViewportId, (u32, u32)>,
    pub(crate) custom_viewport_last_entries: Vec<CustomViewportFrameEntry>,
    pub(crate) last_texture_blurs: Vec<TextureBlurRequest>,
    pub(crate) last_blur_primitive_targets: Vec<BlurPrimitiveTarget>,
    pub(crate) custom_viewport_pending_dispatches: u32,
    pub(crate) custom_viewport_render_scale_overrides: FxHashMap<unbound_gpu::ViewportId, f32>,
    pub(crate) custom_viewport_scale_dirty: bool,
    pub(crate) custom_viewport_frame_resize_count: u32,
    pub(crate) current_modifiers: Modifiers,
    pub(crate) tray_host: Rc<RefCell<ManagedTrayHost>>,
    pub(crate) waker: SharedAppWaker,
    pub(crate) caret_blink: CaretBlinkController,
    pub(crate) scale_osd_captured_left: bool,
    pub(crate) registered_path_pickers: Vec<u64>,
    pub(crate) registered_path_pickers_meta: Vec<crate::path_picker_drop::RegisteredPathPickerMeta>,
    pub(crate) path_picker_drop_targets: Vec<crate::path_picker_drop::PathPickerDropTargetInfo>,
    pub(crate) path_picker_drop_targets_handle:
        crate::path_picker_drop::PathPickerDropTargetsHandle,
    pub(crate) pending_path_picker_drop: Option<crate::path_picker_drop::PendingPathPickerDrop>,
    pub(crate) last_path_picker_drop_outcome:
        Option<crate::path_picker_drop::PathPickerDropOutcome>,
    pub(crate) last_inbound_drag_consumed_by_widget: bool,
    pub(crate) path_picker_inputs: FxHashMap<u64, u64>,
    pub(crate) managed_path_pickers:
        FxHashMap<u64, crate::path_picker_dialog::ManagedPathPickerBinding>,
    pub(crate) in_flight_path_pickers: FxHashMap<u64, Option<String>>,
    pub(crate) path_completer: Option<crate::path_completion::AsyncPathCompleter>,
    pub(crate) path_completion_cache: FxHashMap<u64, (u64, String, Vec<String>)>,
    pub(crate) path_picker_descs: FxHashMap<u64, unbound_widgets::PathPickerDesc>,
    pub(crate) path_picker_persisted_history:
        std::collections::BTreeMap<unbound_widgets::PersistKey, Vec<String>>,
    pub(crate) text_input_last_committed: FxHashMap<u64, String>,
    pub(crate) last_programmatic_focus_key: Option<u64>,
    pub(crate) host_capabilities: crate::host_capabilities::HostCapabilities,
}

impl<A: Application> AppRuntime<A> {
    pub fn new(app: A, viewport: Vec2) -> Self {
        Self::with_tray_backend(app, viewport, unbound_platform::default_tray_backend())
    }

    pub fn with_host_capabilities(
        app: A,
        viewport: Vec2,
        host_capabilities: crate::host_capabilities::HostCapabilities,
    ) -> Self {
        Self::with_tray_backend_and_host_capabilities(
            app,
            viewport,
            unbound_platform::default_tray_backend(),
            host_capabilities,
        )
    }

    #[must_use]
    pub const fn host_capabilities(&self) -> &crate::host_capabilities::HostCapabilities {
        &self.host_capabilities
    }

    #[must_use]
    pub const fn host_profile(&self) -> crate::host_capabilities::HostProfile {
        self.host_capabilities.profile
    }

    pub fn set_waker(&mut self, waker: Arc<dyn AppWaker>) {
        let tray_waker_target = Arc::clone(&waker);
        self.tray_host
            .borrow_mut()
            .set_waker(Some(Arc::new(move || {
                tray_waker_target.wake();
            })));
        let drag_wake_target = Arc::clone(&waker);
        let drag_wake = crate::splash::WakeHandle::new();
        drag_wake.set(Arc::new(move || {
            drag_wake_target.wake();
        }));
        self.external_drag_probe.set_wake_handle(drag_wake);
        self.waker.set(waker);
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

    pub(crate) fn text_engine_mut(&mut self) -> &mut TextEngine {
        &mut self.text_engine
    }

    #[must_use]
    pub const fn command_registry(&self) -> &CommandRegistry {
        &self.command_registry
    }

    pub fn register_command(&mut self, meta: CommandMeta) {
        self.command_registry.register(meta);
        self.rebuild_shortcut_engine();
    }

    pub fn register_builtin_commands(&mut self) {
        self.command_registry.register_builtin_widget_context();
        if self.host_capabilities.desktop_commands {
            self.command_registry.register_builtin_desktop_shell();
            if !self.host_capabilities.scale_osd {
                let _ = self.command_registry.unregister(&CommandId::new(
                    unbound_input::builtin_commands::VIEW_ZOOM_IN,
                ));
                let _ = self.command_registry.unregister(&CommandId::new(
                    unbound_input::builtin_commands::VIEW_ZOOM_OUT,
                ));
                let _ = self.command_registry.unregister(&CommandId::new(
                    unbound_input::builtin_commands::VIEW_ZOOM_RESET,
                ));
            }
        }
        self.rebuild_shortcut_engine();
    }

    #[must_use]
    pub(crate) fn is_node_or_ancestor_in_input_passthrough(&self, node: u64) -> bool {
        if node == 0 {
            return false;
        }
        if self.input_passthrough_nodes.contains(&node)
            || self
                .collector
                .focus_tree()
                .is_node_in_input_passthrough(FocusId::new(node))
        {
            return true;
        }
        if let Some(owner) = self.resolve_mounted_widget_key(node)
            && owner != node
            && (self.input_passthrough_nodes.contains(&owner)
                || self
                    .collector
                    .focus_tree()
                    .is_node_in_input_passthrough(FocusId::new(owner)))
        {
            return true;
        }
        if let Some(&world_id) = self.node_keys.get(&node) {
            let mut curr = world_id;
            for _ in 0..MAX_BUBBLE_DEPTH {
                let Some(data) = self.world.get(curr) else {
                    break;
                };
                if data.desc.key != 0
                    && (self.input_passthrough_nodes.contains(&data.desc.key)
                        || self
                            .collector
                            .focus_tree()
                            .is_node_in_input_passthrough(FocusId::new(data.desc.key)))
                {
                    return true;
                }
                if data.parent == curr {
                    break;
                }
                curr = data.parent;
            }
        }
        false
    }

    #[must_use]
    pub(crate) fn is_pointer_in_input_passthrough(&self, node: Option<u64>, pos: Vec2) -> bool {
        if let Some(k) = node.filter(|&k| k != 0) {
            if self.is_node_or_ancestor_in_input_passthrough(k) {
                return true;
            }
            if self.ctx.overlay_nodes.borrow().contains(&k) {
                return false;
            }
        }
        self.input_passthrough_rects
            .iter()
            .any(|rect| rect.contains_point(pos))
    }

    #[must_use]
    pub(crate) fn is_keyboard_input_passthrough_active(&self) -> bool {
        if let Some(fid) = self.ctx.focused_id() {
            return self.is_node_or_ancestor_in_input_passthrough(fid.raw());
        }
        self.is_pointer_in_input_passthrough(self.router.hover(), self.ctx.pointer)
    }

    #[must_use]
    pub(crate) fn effective_text_context_menu_fallback(&self, node: u64, anchor: Vec2) -> bool {
        self.host_capabilities.text_context_menu_fallback
            && !self.is_pointer_in_input_passthrough(Some(node), anchor)
    }

    #[must_use]
    pub(crate) fn effective_ctrl_wheel_zoom_enabled(&self, node: Option<u64>, pos: Vec2) -> bool {
        self.host_capabilities.scale_osd
            && self.ctx.scale_osd_config().ctrl_wheel_zoom
            && !self.is_pointer_in_input_passthrough(node, pos)
    }

    #[must_use]
    pub(crate) fn effective_landmark_f6_enabled(&self) -> bool {
        self.host_capabilities.desktop_commands && !self.is_keyboard_input_passthrough_active()
    }

    #[must_use]
    pub(crate) fn effective_desktop_commands_enabled(&self) -> bool {
        self.host_capabilities.desktop_commands && !self.is_keyboard_input_passthrough_active()
    }

    #[must_use]
    pub(crate) fn effective_bare_surface_tab_passthrough(&self) -> bool {
        !self.effective_desktop_commands_enabled()
            && self.ctx.focused_raw().is_none()
            && !self.overlays.is_modal_active()
    }

    #[must_use]
    pub(crate) fn is_explicit_editable_input_widget(
        &self,
        owner_key: Option<u64>,
        node: u64,
    ) -> bool {
        let key = owner_key.unwrap_or(node);
        if key == 0 {
            return false;
        }
        if let Some((_, widget)) = self.mounted_widgets.get(&key) {
            let any = widget.as_any();
            if let Some(desc) = any.downcast_ref::<unbound_widgets::TextInputDesc>() {
                return !desc.password && !desc.disabled && !desc.read_only;
            }
            if let Some(desc) = any.downcast_ref::<unbound_widgets::TextAreaDesc>() {
                return !desc.disabled && !desc.read_only;
            }
            if let Some(desc) = any.downcast_ref::<unbound_widgets::CodeEditorDesc>() {
                return !desc.read_only;
            }
            if any.is::<unbound_widgets::SearchBoxDesc>()
                || any.is::<unbound_widgets::AddressBarDesc>()
                || any.is::<unbound_widgets::ComboboxDesc>()
            {
                return true;
            }
        }
        self.collector
            .focus_tree()
            .node(FocusId::new(key))
            .is_some_and(|n| matches!(n.text_input, unbound_input::TextInputMode::Active { .. }))
    }

    #[must_use]
    pub const fn keymap_overrides(&self) -> &KeymapOverrides {
        &self.keymap_overrides
    }

    pub fn set_keymap_overrides(&mut self, overrides: KeymapOverrides) {
        self.keymap_overrides = overrides;
        self.rebuild_shortcut_engine();
        self.notify_keymap_overrides_changed();
    }

    pub fn apply_keymap_override(
        &mut self,
        id: CommandId,
        sequence: InputSequence,
        phase: TriggerPhase,
        context: Option<String>,
    ) -> bool {
        if is_forbidden_global_left_click(&sequence, phase, context.as_deref()) {
            return false;
        }
        self.keymap_overrides
            .set_binding(id, sequence, phase, context);
        self.rebuild_shortcut_engine();
        self.notify_keymap_overrides_changed();
        true
    }

    pub fn reset_keymap_override(&mut self, id: &CommandId) {
        self.keymap_overrides.reset_command(id);
        self.rebuild_shortcut_engine();
        self.notify_keymap_overrides_changed();
    }

    pub fn reset_all_keymap_overrides(&mut self) {
        self.keymap_overrides.reset_all();
        self.rebuild_shortcut_engine();
        self.notify_keymap_overrides_changed();
    }

    pub fn on_keymap_overrides_changed(&mut self, cb: impl FnMut(&KeymapOverrides) + 'static) {
        self.on_keymap_override_changed = Some(Box::new(cb));
    }

    #[must_use]
    pub fn effective_bindings(&self) -> Vec<EffectiveBinding> {
        self.command_registry
            .resolve_effective_bindings(&self.keymap_overrides)
    }

    #[must_use]
    pub fn detect_command_conflicts(
        &self,
        candidate_id: &CommandId,
        candidate_seq: &InputSequence,
        candidate_phase: TriggerPhase,
        candidate_ctx: Option<&str>,
    ) -> Vec<ShortcutConflict> {
        let effective = self.effective_bindings();
        detect_conflicts(
            candidate_id,
            candidate_seq,
            candidate_phase,
            candidate_ctx,
            &effective,
        )
    }

    fn notify_keymap_overrides_changed(&mut self) {
        if let Some(ref mut cb) = self.on_keymap_override_changed {
            cb(&self.keymap_overrides);
        }
    }

    fn resolve_consumed_mouse_button(
        &self,
        matches: &[unbound_input::ShortcutMatch<CommandId>],
    ) -> Option<PointerButton> {
        matches
            .iter()
            .find_map(|m| match m.chord.key {
                unbound_input::InputKey::Mouse(MouseButton::Left) => Some(PointerButton::Left),
                unbound_input::InputKey::Mouse(MouseButton::Right) => Some(PointerButton::Right),
                unbound_input::InputKey::Mouse(MouseButton::Middle) => Some(PointerButton::Middle),
                unbound_input::InputKey::Mouse(MouseButton::X1) => Some(PointerButton::Back),
                unbound_input::InputKey::Mouse(MouseButton::X2) => Some(PointerButton::Forward),
                _ => None,
            })
            .or_else(|| self.locked_pointer_target.as_ref().map(|(btn, _)| *btn))
            .or(self.active_pointer_down_button)
    }

    fn build_mouse_chord(&self, button: PointerButton) -> InputChord {
        let mut chord = InputChord::mouse(MouseButton::from(button));
        chord.ctrl = self.current_modifiers.ctrl;
        chord.shift = self.current_modifiers.shift;
        chord.alt = self.current_modifiers.alt;
        chord.meta = self.current_modifiers.meta;
        chord
    }

    pub fn set_glyph_base_layer(&mut self, base_layer: u32) {
        self.glyph_cache.set_base_layer(base_layer);
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
    }

    #[must_use]
    pub const fn full_viewport(&self) -> Vec2 {
        self.full_viewport
    }

    #[must_use]
    pub const fn performance(&self) -> &PerformanceCollector {
        &self.performance
    }

    pub fn performance_mut(&mut self) -> &mut PerformanceCollector {
        &mut self.performance
    }

    pub fn set_allocator_stats_provider(
        &mut self,
        provider: Option<Arc<dyn AllocatorStatsProvider>>,
    ) {
        self.allocator_stats_provider = provider;
    }

    #[must_use]
    pub const fn host_primitive_count(&self) -> usize {
        self.host_primitive_count
    }

    #[must_use]
    pub const fn host_backdrop_count(&self) -> usize {
        self.host_backdrop_count
    }

    #[must_use]
    pub const fn last_host_offset(&self) -> Vec2 {
        self.last_host_offset
    }

    #[must_use]
    pub fn host_primitives(&self) -> &[GpuPrimitiveInstance] {
        let end = self
            .host_primitive_count
            .min(self.collector.primitives.len());
        &self.collector.primitives[..end]
    }

    #[must_use]
    pub const fn host_glyph_count(&self) -> u32 {
        self.host_glyph_count
    }

    #[must_use]
    pub fn glyph_atlas_bytes(&self) -> u32 {
        u32::try_from(self.glyph_cache.atlas_memory_bytes()).unwrap_or(u32::MAX)
    }

    #[must_use]
    pub const fn last_frame_cpu_timing(&self) -> CpuStageTiming {
        self.last_frame_cpu_timing
    }

    #[must_use]
    pub fn framework_ram_breakdown(&self) -> FrameworkRamBreakdown {
        let node_count = self.world.len() as u64;
        let ui_world_bytes = node_count.saturating_mul(256);
        let layout_cache_bytes = node_count.saturating_mul(128);
        let glyph_cache_bytes = self.glyph_cache.atlas_memory_bytes();
        let scene_buffer_bytes = (self.collector.primitives.capacity() as u64
            + self.previous_primitives.capacity() as u64)
            .saturating_mul(core::mem::size_of::<GpuPrimitiveInstance>() as u64)
            .saturating_add(
                (self.collector.payloads.capacity() as u64
                    + self.previous_payloads.capacity() as u64)
                    .saturating_mul(core::mem::size_of::<GpuPayload>() as u64),
            )
            .saturating_add(
                (self.collector.transforms.capacity() as u64
                    + self.previous_transforms.capacity() as u64)
                    .saturating_mul(core::mem::size_of::<GpuTransform>() as u64),
            )
            .saturating_add(
                (self.collector.clips.capacity() as u64 + self.previous_clips.capacity() as u64)
                    .saturating_mul(core::mem::size_of::<GpuClipNode>() as u64),
            );
        let resource_cache_bytes = self.asset_hub.estimated_tracked_vram_bytes();
        FrameworkRamBreakdown {
            ui_world_bytes,
            layout_cache_bytes,
            glyph_cache_bytes,
            scene_buffer_bytes,
            resource_cache_bytes,
        }
    }

    #[must_use]
    pub fn collect_ram_ledger(&self) -> RamLedger {
        let provider = self.allocator_stats_provider.as_deref();
        collect_ram_ledger(self.framework_ram_breakdown(), provider)
    }

    pub fn record_frame_telemetry(&mut self, input: FrameTelemetryInput) {
        self.sync_performance_commands_from_ctx();
        if !self.performance.is_active() {
            self.performance.note_frame_timestamp(input.now_ms);
            self.ctx.perf_monitor_visible = false;
            self.sync_devtools_context_overrides();
            return;
        }
        self.performance.record_frame(input);
        self.ctx.performance_snapshot = self.performance.snapshot().clone();
        self.ctx.perf_monitor_visible = self.performance.is_overlay_visible();
        self.sync_devtools_context_overrides();
    }

    pub fn finish_gpu_frame_telemetry(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
        swapchain_vram_bytes: u64,
        render_ms: f32,
        incremental_upload: bool,
    ) {
        let now_ms = self.ctx.time * 1000.0;
        self.sync_performance_commands_from_ctx();
        if !self.performance.is_active() {
            self.performance.note_frame_timestamp(now_ms);
            self.ctx.perf_monitor_visible = false;
            return;
        }

        let mut cpu = self.last_frame_cpu_timing;
        cpu.render_ms = render_ms.max(0.0);
        self.last_frame_cpu_timing = cpu;
        let work_ms = cpu.total_ms();

        let mut gpu_stats = renderer.last_stats();
        let host_submitted = u32::try_from(self.host_primitive_count).unwrap_or(u32::MAX);
        gpu_stats.submitted = host_submitted;
        let (retired_visible_primitives, retired_draw_calls) = renderer.retired_draw_stats();
        let visible_primitives = retired_visible_primitives.min(host_submitted);
        let gpu_timing = renderer.last_retired_gpu_timing();
        let gpu_watermark = renderer.memory_watermark();
        let glyph_count = self.host_glyph_count;
        let glyph_atlas_bytes = self.glyph_atlas_bytes();

        self.record_frame_telemetry(FrameTelemetryInput {
            now_ms,
            work_ms,
            cpu,
            gpu_timing,
            gpu_stats,
            visible_primitives,
            retired_draw_calls,
            glyph_count,
            incremental_upload,
            gpu_watermark,
            glyph_atlas_bytes,
        });

        let devtools_open = self.inspector.enabled();
        let dt_state = self.inspector.devtools();
        let needs_ram_sample = self.performance.is_recording()
            || (devtools_open
                && dt_state.active_panel == unbound_devtools::DevToolsPanel::Performance
                && dt_state.active_perf_view == unbound_devtools::PerformanceSubView::MemoryVram);
        let needs_vram_sample = needs_ram_sample
            || (devtools_open && dt_state.active_panel == unbound_devtools::DevToolsPanel::Vram);
        if (needs_ram_sample || needs_vram_sample) && self.performance.should_sample_memory(now_ms)
        {
            if needs_ram_sample {
                let ram = self.collect_ram_ledger();
                self.performance.update_ram_ledger(ram);
            }
            if needs_vram_sample {
                let ledger = renderer.memory_ledger(swapchain_vram_bytes);
                let vram = renderer
                    .gpu
                    .query_vram_telemetry(ledger.total_tracked_bytes());
                self.performance
                    .update_vram_ledger(VramLedgerSnapshot::from_gpu(ledger, vram));
            }
            self.performance.mark_memory_sampled(now_ms);
        }

        if self.performance.take_tlsf_topology_request() {
            let mut topology = unbound_gpu::TlsfTopologySnapshot::default();
            renderer.export_tlsf_topology(&mut topology);
            self.performance.store_tlsf_topology(topology);
        }
    }

    pub fn set_vram_export_dir(&mut self, dir: Option<std::path::PathBuf>) {
        self.vram_export_dir = dir;
    }

    #[must_use]
    pub fn vram_export_dir_or_default(&self) -> std::path::PathBuf {
        self.vram_export_dir
            .clone()
            .unwrap_or_else(|| self.render_captures.default_vram_export_dir())
    }

    #[must_use]
    pub fn has_active_vram_export(&self) -> bool {
        self.pending_vram_export.is_some()
            || self.active_vram_readback.is_some()
            || self.active_vram_encode_rx.is_some()
    }

    pub fn queue_vram_png_export(&mut self, resource_id: u64) {
        self.pending_vram_export = Some(resource_id);
        self.inspector.devtools_mut().vram.export_state =
            unbound_devtools::VramExportState::InProgress { resource_id };
    }

    pub fn collect_vram_inventory_l1(
        &self,
        renderer: &unbound_gpu::Renderer,
        swapchain_meta: unbound_gpu::vram_inventory::SwapchainVramMeta,
    ) -> unbound_gpu::vram_inventory::GpuVramInventorySnapshot {
        use unbound_gpu::vram_inventory::VramResourceKind;
        let mut snapshot = renderer.vram_inventory_snapshot(swapchain_meta);
        for res in &mut snapshot.resources {
            let page_pixels = u64::from(res.width)
                .saturating_mul(u64::from(res.height))
                .max(1);
            match res.kind {
                VramResourceKind::GlyphAtlasPage => {
                    if let Some(layer) = res.layer_index {
                        if layer >= unbound_icons::ICON_R8_BASE_LAYER {
                            let items = self.icon_atlas.packing_snapshot_r8(layer);
                            let used_px: u64 = items
                                .iter()
                                .map(|i| u64::from(i.phys_w) * u64::from(i.phys_h))
                                .sum();
                            res.debug_label = Some(format!("IconAtlas R8 Page {layer}"));
                            res.sub_item_count = items.len() as u32;
                            res.occupancy_ratio =
                                Some((used_px as f32 / page_pixels as f32).clamp(0.0, 1.0));
                        } else {
                            let items = self.glyph_cache.atlas.packing_snapshot_r8(layer);
                            let used_px: u64 = items
                                .iter()
                                .map(|(_, s)| u64::from(s.w) * u64::from(s.h))
                                .sum();
                            res.debug_label = Some(format!("GlyphAtlas R8 Page {layer}"));
                            res.sub_item_count = items.len() as u32;
                            res.occupancy_ratio =
                                Some((used_px as f32 / page_pixels as f32).clamp(0.0, 1.0));
                        }
                    }
                }
                VramResourceKind::ImageAtlasPage => {
                    if let Some(layer) = res.layer_index {
                        if layer >= unbound_icons::ICON_RGBA8_BASE_LAYER {
                            let items = self.icon_atlas.packing_snapshot_rgba8(layer);
                            let used_px: u64 = items
                                .iter()
                                .map(|i| u64::from(i.phys_w) * u64::from(i.phys_h))
                                .sum();
                            res.debug_label = Some(format!("IconAtlas RGBA8 Page {layer}"));
                            res.sub_item_count = items.len() as u32;
                            res.occupancy_ratio =
                                Some((used_px as f32 / page_pixels as f32).clamp(0.0, 1.0));
                        } else {
                            let asset_items = self.asset_hub.rgba_atlas_items_on_layer(layer);
                            let glyph_items = self.glyph_cache.atlas.packing_snapshot_rgba(layer);
                            let used_px: u64 = asset_items
                                .iter()
                                .map(|(_, _, _, sz)| {
                                    (sz.x.max(0.0) as u64) * (sz.y.max(0.0) as u64)
                                })
                                .sum::<u64>()
                                + glyph_items
                                    .iter()
                                    .map(|(_, s)| u64::from(s.w) * u64::from(s.h))
                                    .sum::<u64>();
                            res.debug_label = Some(format!("ImageAtlas RGBA8 Page {layer}"));
                            res.sub_item_count = (asset_items.len() + glyph_items.len()) as u32;
                            res.occupancy_ratio =
                                Some((used_px as f32 / page_pixels as f32).clamp(0.0, 1.0));
                        }
                    }
                }
                VramResourceKind::TileAtlasPage => {
                    if let Some(slot) = res.bindless_slot {
                        let items = self.asset_hub.tile_atlas().page_items_by_slot(slot);
                        if res.debug_label.is_none() {
                            res.debug_label = Some(format!("TileAtlas Page (slot {slot})"));
                        }
                        res.sub_item_count = items.len() as u32;
                    }
                }
                VramResourceKind::Bc7AtlasPage => {
                    if let Some(slot) = res.bindless_slot {
                        let items = self.asset_hub.bc7_page_items_by_slot(slot);
                        if res.debug_label.is_none() {
                            res.debug_label = Some(format!("Bc7Atlas Page (slot {slot})"));
                        }
                        res.sub_item_count = items.len() as u32;
                    }
                }
                VramResourceKind::ExternalTexture | VramResourceKind::Bc7ExternalImage => {
                    if let Some(slot) = res.bindless_slot
                        && let Some(label) = self.asset_hub.slot_debug_label(slot)
                    {
                        res.debug_label = Some(label.to_string());
                    }
                }
                VramResourceKind::ExternalBlurTexture => {
                    if let Some(slot) = res.bindless_slot {
                        if let Some(label) = self.asset_hub.slot_debug_label(slot) {
                            res.debug_label = Some(label.to_string());
                        } else if res.debug_label.is_none() {
                            res.debug_label = Some(format!("Blur Output (slot {slot})"));
                        }
                    }
                }
                VramResourceKind::VideoSurface => {
                    if let Some(slot) = res.bindless_slot {
                        if let Some(label) = self.asset_hub.slot_debug_label(slot) {
                            res.debug_label = Some(label.to_string());
                        } else if res.debug_label.is_none() {
                            res.debug_label = Some(format!("Video Surface (slot {slot})"));
                        }
                    }
                }
                _ => {}
            }
        }
        snapshot
    }

    fn collect_active_vram_l2_targets(&self) -> Vec<u64> {
        let vram = &self.inspector.devtools().vram;
        let mut ids: Vec<u64> = vram.expanded_pages.iter().copied().collect();
        if let Some(sel) = vram.selection {
            let sel_id = match sel {
                unbound_devtools::VramSelection::Resource(id)
                | unbound_devtools::VramSelection::SubItem {
                    resource_id: id, ..
                }
                | unbound_devtools::VramSelection::UncapPage(id) => Some(id),
                unbound_devtools::VramSelection::Category(_) => None,
            };
            if let Some(id) = sel_id
                && !ids.contains(&id)
            {
                ids.push(id);
            }
        }
        ids
    }

    pub fn collect_vram_sub_items_l2(
        &self,
        res: &unbound_gpu::vram_inventory::VramResourceSummary,
    ) -> Vec<unbound_gpu::vram_inventory::VramSubItem> {
        use unbound_gpu::vram_inventory::{VramResourceKind, VramSubItem, VramSubItemRect};
        match res.kind {
            VramResourceKind::GlyphAtlasPage => {
                let Some(layer) = res.layer_index else {
                    return Vec::new();
                };
                if layer >= unbound_icons::ICON_R8_BASE_LAYER {
                    self.icon_atlas
                        .packing_snapshot_r8(layer)
                        .into_iter()
                        .map(|item| VramSubItem {
                            label: format!("Icon {:?}", item.key),
                            pixel_rect: VramSubItemRect {
                                x: item.x,
                                y: item.y,
                                width: u32::from(item.phys_w),
                                height: u32::from(item.phys_h),
                            },
                            uv_rect: item.uv_rect,
                            bytes: u64::from(item.phys_w) * u64::from(item.phys_h),
                            meta: format!("{:?} L{}", item.format, item.layer),
                        })
                        .collect()
                } else {
                    self.glyph_cache
                        .atlas
                        .packing_snapshot_r8(layer)
                        .into_iter()
                        .map(|(key, slot)| VramSubItem {
                            label: format!("Glyph face:{} id:{}", key.face, key.glyph_id),
                            pixel_rect: VramSubItemRect {
                                x: slot.x,
                                y: slot.y,
                                width: slot.w,
                                height: slot.h,
                            },
                            uv_rect: slot.uv,
                            bytes: u64::from(slot.w) * u64::from(slot.h),
                            meta: format!(
                                "size_q4:{} w:{} sdf:{}",
                                key.size_q4, key.weight, key.sdf
                            ),
                        })
                        .collect()
                }
            }
            VramResourceKind::ImageAtlasPage => {
                let Some(layer) = res.layer_index else {
                    return Vec::new();
                };
                if layer >= unbound_icons::ICON_RGBA8_BASE_LAYER {
                    self.icon_atlas
                        .packing_snapshot_rgba8(layer)
                        .into_iter()
                        .map(|item| VramSubItem {
                            label: format!("Icon {:?}", item.key),
                            pixel_rect: VramSubItemRect {
                                x: item.x,
                                y: item.y,
                                width: u32::from(item.phys_w),
                                height: u32::from(item.phys_h),
                            },
                            uv_rect: item.uv_rect,
                            bytes: u64::from(item.phys_w) * u64::from(item.phys_h) * 4,
                            meta: format!("{:?} L{}", item.format, item.layer),
                        })
                        .collect()
                } else {
                    let rw = res.width.max(1) as f32;
                    let rh = res.height.max(1) as f32;
                    let mut out: Vec<VramSubItem> = self
                        .asset_hub
                        .rgba_atlas_items_on_layer(layer)
                        .into_iter()
                        .map(|(asset_id, label, uv, size)| {
                            let pw = size.x.round().max(1.0) as u32;
                            let ph = size.y.round().max(1.0) as u32;
                            VramSubItem {
                                label: label.map_or_else(
                                    || format!("Asset #{}", asset_id.raw()),
                                    str::to_string,
                                ),
                                pixel_rect: VramSubItemRect {
                                    x: (uv.origin.x * rw).round().max(0.0) as u32,
                                    y: (uv.origin.y * rh).round().max(0.0) as u32,
                                    width: pw,
                                    height: ph,
                                },
                                uv_rect: [uv.origin.x, uv.origin.y, uv.max().x, uv.max().y],
                                bytes: u64::from(pw) * u64::from(ph) * 4,
                                meta: format!("RGBA8 {}x{}", pw, ph),
                            }
                        })
                        .collect();
                    out.extend(
                        self.glyph_cache
                            .atlas
                            .packing_snapshot_rgba(layer)
                            .into_iter()
                            .map(|(key, slot)| VramSubItem {
                                label: format!("ColorGlyph face:{} id:{}", key.face, key.glyph_id),
                                pixel_rect: VramSubItemRect {
                                    x: slot.x,
                                    y: slot.y,
                                    width: slot.w,
                                    height: slot.h,
                                },
                                uv_rect: slot.uv,
                                bytes: u64::from(slot.w) * u64::from(slot.h) * 4,
                                meta: format!("size_q4:{} w:{}", key.size_q4, key.weight),
                            }),
                    );
                    out
                }
            }
            VramResourceKind::TileAtlasPage => {
                let Some(slot) = res.bindless_slot else {
                    return Vec::new();
                };
                self.asset_hub
                    .tile_atlas()
                    .page_items_by_slot(slot)
                    .into_iter()
                    .map(|item| VramSubItem {
                        label: item
                            .label
                            .map_or_else(|| format!("Tile #{}", item.cell_index), str::to_string),
                        pixel_rect: VramSubItemRect {
                            x: item.x,
                            y: item.y,
                            width: item.content_width,
                            height: item.content_height,
                        },
                        uv_rect: item.uv_bounds,
                        bytes: u64::from(item.content_width) * u64::from(item.content_height) * 4,
                        meta: format!("cell {}", item.cell_index),
                    })
                    .collect()
            }
            VramResourceKind::Bc7AtlasPage => {
                let Some(slot) = res.bindless_slot else {
                    return Vec::new();
                };
                self.asset_hub
                    .bc7_page_items_by_slot(slot)
                    .into_iter()
                    .map(|item| VramSubItem {
                        label: item.label.map_or_else(
                            || format!("BC7 Asset #{}", item.asset_id.raw()),
                            str::to_string,
                        ),
                        pixel_rect: VramSubItemRect {
                            x: item.x,
                            y: item.y,
                            width: item.width,
                            height: item.height,
                        },
                        uv_rect: item.uv_bounds,
                        bytes: item.vram_bytes,
                        meta: format!("BC7 {}x{}", item.width, item.height),
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    fn vram_preview_source(
        binding: &unbound_devtools::VramPreviewBinding,
    ) -> Option<unbound_gpu::vram_inventory::ReadbackTextureSource> {
        use unbound_gpu::vram_inventory::{ReadbackTextureSource, VramResourceKind};
        match binding.kind {
            VramResourceKind::GlyphAtlasPage => {
                binding.layer_index.map(ReadbackTextureSource::AtlasR8Layer)
            }
            VramResourceKind::ImageAtlasPage => binding
                .layer_index
                .map(ReadbackTextureSource::AtlasRgba8Layer),
            _ => binding
                .bindless_slot
                .map(ReadbackTextureSource::ExternalSlot),
        }
    }

    pub fn prepare_docked_vram_preview(&mut self, renderer: &mut unbound_gpu::Renderer) -> bool {
        let Some((prim_idx, binding)) = self.pending_docked_vram_preview else {
            return false;
        };
        let frozen = self.inspector.devtools().vram.frozen;
        let expected_gen = self
            .inspector
            .vram_inventory()
            .and_then(|inv| inv.resources.iter().find(|r| r.id == binding.resource_id))
            .map(|r| r.generation)
            .unwrap_or(0);
        let resolved = Self::vram_preview_source(&binding).and_then(|src| {
            let view = renderer.resolve_vram_preview_view(src)?;
            let live_gen = renderer.vram_resource_generation(src)?;
            Some((view, live_gen))
        });
        match resolved {
            Some((view, live_gen)) if !frozen || live_gen == expected_gen => {
                if let Ok(slot) = renderer.bind_vram_preview_view(view)
                    && let Some(prim) = self.collector.primitives.get_mut(prim_idx)
                {
                    prim.border_token_or_tex = slot;
                    return true;
                }
            }
            _ => {
                if frozen {
                    self.inspector
                        .mark_frozen_vram_resource_stale(binding.resource_id);
                }
                if let Some(prim) = self.collector.primitives.get_mut(prim_idx) {
                    prim.size = [0.0; 2];
                }
                let _ = renderer.wait_all_in_flight_and_unbind_preview();
            }
        }
        false
    }

    #[must_use]
    pub const fn frame_count(&self) -> u64 {
        self.frame_count
    }

    pub fn resolve_undocked_vram_preview(
        &mut self,
        renderer: &unbound_gpu::Renderer,
        binding: Option<unbound_devtools::VramPreviewBinding>,
    ) -> Option<(
        crate::devtools_window::VramPreviewTargetKey,
        unbound_gpu::vk::ImageView,
    )> {
        let binding = binding?;
        let frozen = self.inspector.devtools().vram.frozen;
        let expected_gen = self
            .inspector
            .vram_inventory()
            .and_then(|inv| inv.resources.iter().find(|r| r.id == binding.resource_id))
            .map(|r| r.generation)
            .unwrap_or(0);
        let resolved = Self::vram_preview_source(&binding).and_then(|src| {
            let view = renderer.resolve_vram_preview_view(src)?;
            let live_gen = renderer.vram_resource_generation(src)?;
            Some((view, live_gen))
        });
        match resolved {
            Some((view, live_gen)) if !frozen || live_gen == expected_gen => Some((
                crate::devtools_window::VramPreviewTargetKey {
                    kind: binding.kind,
                    resource_id: binding.resource_id,
                    slot_or_layer: binding.bindless_slot.or(binding.layer_index).unwrap_or(0),
                    generation: live_gen,
                },
                view,
            )),
            _ => {
                if frozen {
                    self.inspector
                        .mark_frozen_vram_resource_stale(binding.resource_id);
                }
                None
            }
        }
    }

    fn poll_vram_export_tasks(&mut self, renderer: &mut unbound_gpu::Renderer) -> bool {
        let mut changed = false;

        if let Some(task) = self.active_vram_encode_rx.take() {
            match task.rx.try_recv() {
                Ok(Ok(path)) => {
                    let elapsed_ms = task
                        .started_at
                        .elapsed()
                        .as_millis()
                        .min(u128::from(u32::MAX)) as u32;
                    self.inspector.devtools_mut().vram.export_state =
                        unbound_devtools::VramExportState::Completed {
                            message: format!("{} ({elapsed_ms} ms)", path.display()),
                            frames_remaining: 180,
                        };
                    changed = true;
                }
                Ok(Err(err)) => {
                    self.inspector.devtools_mut().vram.export_state =
                        unbound_devtools::VramExportState::Failed {
                            message: err,
                            frames_remaining: 180,
                        };
                    changed = true;
                }
                Err(crossbeam_channel::TryRecvError::Empty) => {
                    self.active_vram_encode_rx = Some(task);
                }
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    self.inspector.devtools_mut().vram.export_state =
                        unbound_devtools::VramExportState::Failed {
                            message: "PNG encoder worker disconnected".to_string(),
                            frames_remaining: 180,
                        };
                    changed = true;
                }
            }
        }

        if let Some(mut readback) = self.active_vram_readback.take() {
            match renderer.poll_texture_readback(&mut readback.job) {
                Ok(Some(pixels)) => {
                    self.spawn_vram_png_encode(readback.output_path, readback.started_at, pixels);
                    changed = true;
                }
                Ok(None) => {
                    self.active_vram_readback = Some(readback);
                }
                Err(err) => {
                    self.inspector.devtools_mut().vram.export_state =
                        unbound_devtools::VramExportState::Failed {
                            message: format!("{err:?}"),
                            frames_remaining: 180,
                        };
                    changed = true;
                }
            }
        }

        if self.active_vram_readback.is_none()
            && self.active_vram_encode_rx.is_none()
            && let Some(resource_id) = self.pending_vram_export.take()
        {
            match self.build_vram_readback_request(renderer, resource_id) {
                Ok((req, filename)) => match renderer.submit_texture_readback(req) {
                    Ok(job) => {
                        let output_path = self.vram_export_dir_or_default().join(filename);
                        self.active_vram_readback = Some(ActiveVramReadback {
                            job,
                            output_path,
                            started_at: std::time::Instant::now(),
                        });
                        self.inspector.devtools_mut().vram.export_state =
                            unbound_devtools::VramExportState::InProgress { resource_id };
                        changed = true;
                    }
                    Err(err) => {
                        self.inspector.devtools_mut().vram.export_state =
                            unbound_devtools::VramExportState::Failed {
                                message: format!("{err:?}"),
                                frames_remaining: 180,
                            };
                        changed = true;
                    }
                },
                Err(err) => {
                    self.inspector.devtools_mut().vram.export_state =
                        unbound_devtools::VramExportState::Failed {
                            message: err,
                            frames_remaining: 180,
                        };
                    changed = true;
                }
            }
        }

        changed
    }

    #[must_use]
    pub fn has_active_vram_readback(&self) -> bool {
        self.active_vram_readback.is_some()
    }

    fn spawn_vram_png_encode(
        &mut self,
        out_path: std::path::PathBuf,
        started_at: std::time::Instant,
        pixels: unbound_gpu::vram_inventory::TextureReadbackResult,
    ) {
        let (tx, rx) = crossbeam_channel::unbounded();
        std::thread::spawn(move || {
            let res = (|| -> Result<Vec<u8>, String> {
                let mut out = Vec::new();
                {
                    let mut encoder = png::Encoder::new(&mut out, pixels.width, pixels.height);
                    encoder.set_color(png::ColorType::Rgba);
                    encoder.set_depth(png::BitDepth::Eight);
                    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
                    writer
                        .write_image_data(&pixels.rgba8)
                        .map_err(|e| e.to_string())?;
                }
                Ok(out)
            })()
            .and_then(|bytes| {
                if let Some(parent) = out_path.parent() {
                    crate::render_capture_store::ensure_private_dir(parent)
                        .map_err(|e| e.to_string())?;
                }
                crate::render_capture_store::write_private_file(&out_path, &bytes)
                    .map_err(|e| e.to_string())?;
                Ok(out_path)
            });
            let _ = tx.send(res);
        });
        self.active_vram_encode_rx = Some(ActiveVramEncodeTask { started_at, rx });
    }

    pub fn flush_active_vram_readback_before_reclaim(&mut self, renderer: &unbound_gpu::Renderer) {
        let Some(mut readback) = self.active_vram_readback.take() else {
            return;
        };
        let res = match renderer.poll_texture_readback(&mut readback.job) {
            Ok(Some(pixels)) => Ok(Some(pixels)),
            Ok(None) => renderer.wait_and_poll_texture_readback(&mut readback.job, 50_000_000),
            Err(err) => Err(err),
        };
        match res {
            Ok(Some(pixels)) => {
                self.spawn_vram_png_encode(readback.output_path, readback.started_at, pixels);
            }
            Ok(None) => {
                self.active_vram_readback = Some(readback);
            }
            Err(err) => {
                self.inspector.devtools_mut().vram.export_state =
                    unbound_devtools::VramExportState::Failed {
                        message: format!("{err:?}"),
                        frames_remaining: 180,
                    };
            }
        }
    }

    fn build_vram_readback_request(
        &mut self,
        renderer: &unbound_gpu::Renderer,
        resource_id: u64,
    ) -> Result<(unbound_gpu::vram_inventory::TextureReadbackRequest, String), String> {
        let frozen = self.inspector.devtools().vram.frozen;
        let channel = self.inspector.devtools().vram.channel;
        let (mut req, expected_gen) = {
            let inv = self
                .inspector
                .vram_inventory()
                .ok_or_else(|| "VRAM inventory snapshot unavailable".to_string())?;
            let res = inv
                .resources
                .iter()
                .find(|r| r.id == resource_id)
                .ok_or_else(|| format!("VRAM resource {resource_id:#x} not found"))?;
            build_vram_readback_request_for_resource(res, channel)?
        };
        match renderer.vram_resource_generation(req.source) {
            Some(live_gen) if !frozen || live_gen == expected_gen => {}
            _ => {
                if frozen {
                    self.inspector.mark_frozen_vram_resource_stale(resource_id);
                }
                return Err(if frozen {
                    "Frozen VRAM resource was released or reallocated; export aborted".to_string()
                } else {
                    "Selected VRAM resource was released; export aborted".to_string()
                });
            }
        }
        let vram_state = &self.inspector.devtools().vram;
        let mut suffix = String::from("full");
        if let Some(unbound_devtools::VramSelection::SubItem {
            resource_id: sel_res,
            sub_item_index,
        }) = vram_state.selection
            && sel_res == resource_id
            && let Some(items) = self.inspector.vram_sub_items_for(resource_id)
            && let Some(sub) = items.get(sub_item_index as usize)
            && sub.pixel_rect.width > 0
            && sub.pixel_rect.height > 0
        {
            req.src_x = sub.pixel_rect.x;
            req.src_y = sub.pixel_rect.y;
            req.width = sub.pixel_rect.width;
            req.height = sub.pixel_rect.height;
            suffix = format!("sub{sub_item_index}");
        }
        let filename = format!("vram_{resource_id:016x}_{suffix}.png");
        Ok((req, filename))
    }

    pub(crate) fn sync_performance_commands_from_ctx(&mut self) {
        if self.ctx.pending_clear_custom_metrics {
            self.ctx.pending_clear_custom_metrics = false;
            self.performance.clear_custom_metrics();
        }
        for (label, value, detail) in self.ctx.pending_custom_metrics.drain(..) {
            self.performance.set_custom_metric(label, value, detail);
        }
        if let Some(vis) = self.ctx.pending_perf_visible.take() {
            let effective_vis = vis && self.host_capabilities.perf_overlay;
            self.performance.set_visible(effective_vis);
            if !effective_vis && self.focus.focused().is_some_and(is_perf_monitor_focus_id) {
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
        }
        if let Some(corner) = self.ctx.pending_perf_corner.take() {
            self.performance.set_corner(corner);
        }
        if let Some(ct) = self.ctx.pending_perf_click_through.take() {
            self.performance.click_through = ct;
            if ct && self.focus.focused().is_some_and(is_perf_monitor_focus_id) {
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
        }
        self.ctx.perf_monitor_visible = self.performance.is_overlay_visible();
    }

    pub fn enable_debug_sanitizers(&mut self, enabled: bool) {
        self.debug_sanitizers = enabled;
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
    }

    #[must_use]
    pub const fn debug_sanitizers_enabled(&self) -> bool {
        self.debug_sanitizers
    }

    pub fn request_full_rebuild(&mut self) {
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::ALL;
        self.glyph_cache.clear();
    }

    pub fn set_clear_alpha(&mut self, alpha: f32) {
        self.clear_alpha = alpha.clamp(0.0, 1.0);
    }

    #[must_use]
    pub const fn clear_alpha(&self) -> f32 {
        self.clear_alpha
    }

    #[must_use]
    pub const fn premultiplied_surface(&self) -> bool {
        self.premultiplied_surface
    }

    pub(crate) fn set_premultiplied_surface(&mut self, supported: bool) {
        self.premultiplied_surface = supported;
    }

    pub fn set_backdrop(&mut self, backdrop: Option<WindowBackdropMaterial>) {
        self.backdrop_intent = AppearanceIntent::Material(backdrop);
        self.ctx.window_backdrop = backdrop;
        self.ctx.pending_backdrop = None;
    }

    #[must_use]
    pub const fn backdrop(&self) -> Option<WindowBackdropMaterial> {
        match self.backdrop_intent {
            AppearanceIntent::Material(mat) => mat,
            AppearanceIntent::AccentTint(_) | AppearanceIntent::Selection { .. } => None,
        }
    }

    pub fn set_backdrop_strength(&mut self, strength: f32) {
        let sanitized = unbound_backdrop::sanitize_backdrop_strength(strength);
        self.backdrop_strength = sanitized;
        self.ctx.backdrop_strength = sanitized;
        self.ctx.pending_backdrop_strength = None;
    }

    #[must_use]
    pub const fn backdrop_strength(&self) -> f32 {
        self.backdrop_strength
    }

    #[cfg(test)]
    pub(crate) fn set_accent_tint(&mut self, argb: u32) {
        self.backdrop_intent = AppearanceIntent::AccentTint(argb);
    }

    #[cfg(test)]
    pub(crate) fn set_backdrop_selection(
        &mut self,
        selection: unbound_backdrop::BackdropSelection,
    ) {
        self.backdrop_intent = AppearanceIntent::Selection {
            selection,
            accent_tint: None,
        };
    }

    #[cfg(test)]
    pub(crate) fn set_backdrop_intent(&mut self, intent: AppearanceIntent) {
        self.backdrop_intent = intent;
    }

    #[must_use]
    pub(crate) const fn backdrop_intent(&self) -> AppearanceIntent {
        self.backdrop_intent
    }

    #[must_use]
    pub fn next_wake_in(&self) -> Option<Duration> {
        let now_ms = self.now_ms();
        let timer_wake = self
            .timers
            .next_deadline_ms()
            .map(|deadline| Duration::from_millis(deadline.saturating_sub(now_ms)));
        let auto_scroll_wake = (self.is_auto_scrolling_moving()
            || self.is_edge_autoscroll_moving())
        .then_some(Duration::from_millis(8));
        let nested_hover_wake = self
            .active_address_bars
            .iter()
            .map(|bar| &bar.shortcut_popover)
            .chain(
                self.active_search_boxes
                    .iter()
                    .map(|sb| &sb.shortcut_popover),
            )
            .chain(
                self.active_context_menus
                    .iter()
                    .filter(|menu| menu.has_footer_popover)
                    .map(|menu| &menu.footer_popover),
            )
            .chain(self.address_bar_hover_popovers.values())
            .chain(self.search_box_hover_popovers.values())
            .chain(self.context_menu_hover_popovers.values())
            .filter(|state| state.open)
            .filter_map(|state| state.close_deadline_ms)
            .min()
            .map(|deadline| Duration::from_millis(deadline.saturating_sub(now_ms)));
        let caret_blink_wake = self.caret_blink.next_wake_in(now_ms);
        let avoidance_anim_wake = self
            .has_active_avoidance_animations
            .then_some(Duration::from_millis(8));
        let resize_settle_wake = self
            .resize_settle_deadline_ms
            .map(|deadline| Duration::from_millis(deadline.saturating_sub(now_ms)));
        let render_capture_wake = self
            .render_captures
            .next_poll_deadline()
            .map(|deadline| deadline.saturating_duration_since(Instant::now()));
        let discrete_anim_wake = self.animation_demand.borrow().discrete_wake_in();
        let loading_discrete_wake = self
            .active_content_animations
            .borrow()
            .loading_discrete_wake;
        let icon_motion_discrete_wake = self.icon_motions.next_discrete_wake_in();
        let preview_capture_wake = self
            .active_preview_scheduler
            .next_wake_in(self.time * 1000.0);
        [
            timer_wake,
            auto_scroll_wake,
            nested_hover_wake,
            caret_blink_wake,
            avoidance_anim_wake,
            resize_settle_wake,
            render_capture_wake,
            discrete_anim_wake,
            loading_discrete_wake,
            icon_motion_discrete_wake,
            preview_capture_wake,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    #[must_use]
    pub const fn shimmer_phase(&self) -> f32 {
        self.shimmer_phase
    }

    #[must_use]
    pub const fn spinner_phase(&self) -> f32 {
        self.spinner_phase
    }

    pub fn request_animation_demand(&self, demand: AnimationDemand) {
        self.animation_demand.borrow_mut().request(demand);
    }

    #[must_use]
    pub fn has_active_animations(&self) -> bool {
        self.animation_demand.borrow().has_continuous()
            || !self.active_tick_widgets.is_empty()
            || self.active_content_animations.borrow().has_continuous
            || self.last_tick_keep_animating
            || self.last_tick_app_animating
            || self.ctx.is_scale_osd_animating()
            || self.has_active_avoidance_animations
            || self.is_auto_scrolling_moving()
            || self.is_edge_autoscroll_moving()
            || self.exploded_view.is_animating()
            || self.layout_transitions.has_active_animations()
            || (self.inspector.enabled()
                && self.inspector.devtools().has_active_layout_transitions())
            || self.overlay_motion.has_active_animations()
            || self.icon_motions.has_continuous_animations()
    }

    #[must_use]
    pub const fn icon_motions(&self) -> &crate::icon_motion::IconMotionController {
        &self.icon_motions
    }

    #[must_use]
    pub fn last_frame_ran_layout(&self) -> bool {
        self.last_frame_ran_layout
    }

    #[must_use]
    pub fn has_active_layout_transitions(&self) -> bool {
        self.layout_transitions.has_active_animations()
    }

    #[must_use]
    pub fn is_pane_transitioning(&self, key: u64) -> bool {
        let store = self.widget_state.borrow();
        store
            .get::<CollapsiblePaneRuntimeState>(key)
            .is_some_and(CollapsiblePaneRuntimeState::is_transitioning)
            || store
                .get::<PresenceRuntimeState>(key)
                .is_some_and(PresenceRuntimeState::is_transitioning)
            || store
                .get::<DynamicSplitPanesRuntimeState>(key)
                .is_some_and(DynamicSplitPanesRuntimeState::is_transitioning)
    }

    #[must_use]
    pub fn collapsible_pane_progress(&self, key: u64) -> Option<f32> {
        let store = self.widget_state.borrow();
        store
            .get::<CollapsiblePaneRuntimeState>(key)
            .map(CollapsiblePaneRuntimeState::progress)
            .or_else(|| {
                store
                    .get::<PresenceRuntimeState>(key)
                    .map(PresenceRuntimeState::progress)
            })
    }

    #[must_use]
    pub fn drawer_openness(&self, key: u64) -> Option<f32> {
        let store = self.widget_state.borrow();
        store
            .get::<unbound_widgets::DrawerState>(key)
            .map(unbound_widgets::DrawerState::openness)
    }

    #[must_use]
    pub fn active_layout_transition_item_count(&self, scope_key: u64) -> usize {
        self.layout_transitions.active_item_count(scope_key)
    }

    #[must_use]
    pub fn active_layout_transition_ghost_count(&self, scope_key: u64) -> usize {
        self.layout_transitions.active_ghost_count(scope_key)
    }

    #[must_use]
    pub fn layout_transition_item_transform(
        &self,
        scope_key: u64,
        item_key: u64,
    ) -> Option<unbound_anim::LayoutItemTransform> {
        self.layout_transitions.item_transform(scope_key, item_key)
    }

    #[must_use]
    pub fn layout_transition_item_kind(
        &self,
        scope_key: u64,
        item_key: u64,
    ) -> Option<unbound_anim::LayoutTransitionKind> {
        self.layout_transitions
            .item_transition_kind(scope_key, item_key)
    }

    #[must_use]
    pub fn animation_demand_fps(&self) -> Option<u32> {
        self.animation_demand.borrow().target_fps()
    }

    pub fn set_caret_blink_period_ms(&mut self, period_ms: u64) {
        let now_ms = self.now_ms();
        if self.caret_blink.set_period_ms(period_ms, now_ms) {
            self.mark(DirtyFlags::PAINT);
        }
    }

    #[must_use]
    pub const fn caret_blink_period_ms(&self) -> u64 {
        self.caret_blink.period_ms()
    }

    fn poll_caret_blink(&mut self) -> DirtyFlags {
        let now_ms = self.now_ms();
        if self.caret_blink.poll(now_ms) {
            self.dirty = self.dirty.merge(DirtyFlags::PAINT);
            DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    fn reset_caret_blink_on_interaction(&mut self) -> DirtyFlags {
        let now_ms = self.now_ms();
        if self.caret_blink.reset(now_ms) {
            self.mark(DirtyFlags::PAINT);
            DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    pub fn poll_async(&mut self) -> DirtyFlags {
        let mut flags = self.poll_pending_path_picker_drop();
        if (self.managed_external_drag_hud.is_some() || self.global_drag_state.is_external_drag())
            && let Some(snapshot) = self.external_drag_probe.handle().try_snapshot()
            && snapshot.completed
            && snapshot.generation_id != self.last_seen_external_drag_probe_gen
        {
            self.last_seen_external_drag_probe_gen = snapshot.generation_id;
            if !self.backfill_external_probe_into_global_drag_state(&snapshot) {
                self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
            flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        while let Ok(event) = self.async_rx.try_recv() {
            flags = flags.merge(self.dispatch(event));
        }
        flags
    }

    fn poll_nested_hover_popovers(&mut self) -> DirtyFlags {
        let now_ms = self.now_ms();
        let mut changed = false;
        for state in self.address_bar_hover_popovers.values_mut() {
            if state.tick(now_ms) {
                changed = true;
            }
        }
        for bar in &mut self.active_address_bars {
            if let Some(&synced) = self.address_bar_hover_popovers.get(&bar.bar_key) {
                if bar.shortcut_popover.open != synced.open {
                    changed = true;
                }
                bar.shortcut_popover = synced;
            } else if bar.shortcut_popover.tick(now_ms) {
                changed = true;
            }
        }
        for state in self.search_box_hover_popovers.values_mut() {
            if state.tick(now_ms) {
                changed = true;
            }
        }
        for sb in &mut self.active_search_boxes {
            if let Some(&synced) = self.search_box_hover_popovers.get(&sb.box_key) {
                if sb.shortcut_popover.open != synced.open {
                    changed = true;
                }
                sb.shortcut_popover = synced;
            } else if sb.shortcut_popover.tick(now_ms) {
                changed = true;
            }
        }
        for state in self.context_menu_hover_popovers.values_mut() {
            if state.tick(now_ms) {
                changed = true;
            }
        }
        for menu in &mut self.active_context_menus {
            if !menu.has_footer_popover {
                continue;
            }
            if let Some(&synced) = self.context_menu_hover_popovers.get(&menu.owner_key) {
                if menu.footer_popover.open != synced.open {
                    changed = true;
                }
                menu.footer_popover = synced;
            } else if menu.footer_popover.tick(now_ms) {
                changed = true;
            }
        }
        if changed {
            self.force_rebuild = true;
            DirtyFlags::LAYOUT | DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    #[must_use]
    pub const fn select_controlled_rollback_count(&self) -> u64 {
        self.select_controlled_rollback_count
    }

    #[must_use]
    pub fn unhit_bound_action_keys(&self) -> &[u64] {
        &self.unhit_bound_action_keys
    }

    pub fn with_state<T: Default + Send + Sync + 'static, R>(
        &mut self,
        key: u64,
        f: impl FnOnce(&mut T) -> R,
    ) -> R {
        let mut store = self.widget_state.borrow_mut();
        f(store.entry(key))
    }

    #[must_use]
    pub fn state_store(&self) -> core::cell::Ref<'_, WidgetStateStore> {
        self.widget_state.borrow()
    }

    #[must_use]
    pub fn widget_rect(&self, key: u64) -> Option<Rect> {
        self.mounted_widgets
            .get(&key)
            .map(|(rect, _)| *rect)
            .or_else(|| live_sub_widget_rect(&self.sub_widget_rects, self.layout_revision, key))
            .or_else(|| {
                self.node_keys
                    .get(&key)
                    .and_then(|node| self.world.get(*node))
                    .map(|node| node.world_rect)
            })
    }

    pub fn rasterize_drag_snapshot_offscreen(
        &self,
        renderer: &mut unbound_gpu::Renderer,
        primary_key: u64,
        secondary_keys: &[u64],
        total_selected: usize,
        config: &unbound_widgets::DragSnapshotCompositeConfig,
        dpi_scale: f32,
    ) -> Result<Option<unbound_gpu::SharedSnapshotTexture>, unbound_gpu::GpuError> {
        let Some(composite) = self.capture_drag_snapshot_composite(
            primary_key,
            secondary_keys,
            total_selected,
            config,
        ) else {
            return Ok(None);
        };
        rasterize_drag_snapshot_composite(renderer, &composite, dpi_scale).map(Some)
    }

    pub fn attach_snapshot_cache_pool(&mut self, pool: SnapshotCachePool) {
        if let Some(mut old) = self.snapshot_cache_pool.take() {
            old.release_all(&mut self.asset_hub);
        }
        self.snapshot_pool_last_observed_purge_epoch = pool.purge_epoch();
        self.snapshot_pool_last_observed_effective_budget = pool.effective_max_bytes();
        self.snapshot_last_viewport_bucket = Some(viewport_to_bucket([
            self.full_viewport.x,
            self.full_viewport.y,
        ]));
        self.snapshot_last_dpi_bucket = Some(dpi_scale_to_bucket(self.ctx.effective_scale()));
        self.active_preview_scheduler.reset();
        self.snapshot_cache_pool = Some(WindowSnapshotPoolBinding::new(pool));
    }

    pub fn detach_snapshot_cache_pool(&mut self) {
        self.active_preview_scheduler.reset();
        self.active_preview_capture_targets.clear();
        self.pending_post_frame_roi_capture = None;
        if let Some(mut old) = self.snapshot_cache_pool.take() {
            old.release_all(&mut self.asset_hub);
        }
    }

    #[must_use]
    pub fn snapshot_cache_pool(&self) -> Option<&SnapshotCachePool> {
        self.snapshot_cache_pool.as_ref().map(|b| b.pool())
    }

    fn has_animating_content_transition_overlapping_roi(&self, roi_logical: [f32; 4]) -> bool {
        let content_hosts = self
            .active_content_animations
            .borrow()
            .content_hosts
            .clone();
        if content_hosts.is_empty() {
            return false;
        }
        let rx0 = roi_logical[0];
        let ry0 = roi_logical[1];
        let rx1 = rx0 + roi_logical[2].max(0.0);
        let ry1 = ry0 + roi_logical[3].max(0.0);
        let store = self.widget_state.borrow();
        content_hosts.into_iter().any(|host_key| {
            let is_anim = store
                .get::<ContentTransitionHostState>(host_key)
                .is_some_and(|st| st.transition().is_animating());
            if !is_anim {
                return false;
            }
            match self.widget_rect(host_key) {
                Some(rect) => {
                    let hx0 = rect.origin.x;
                    let hy0 = rect.origin.y;
                    let hx1 = hx0 + rect.width().max(0.0);
                    let hy1 = hy0 + rect.height().max(0.0);
                    hx0 < rx1 && hx1 > rx0 && hy0 < ry1 && hy1 > ry0
                }
                None => true,
            }
        })
    }

    #[must_use]
    pub fn active_preview_next_deadline_ms(&self) -> Option<f64> {
        self.active_preview_scheduler.next_deadline_ms()
    }

    pub fn sync_snapshot_cache_pool(&mut self) -> WindowSnapshotSyncReport {
        let Some(binding) = self.snapshot_cache_pool.as_mut() else {
            return WindowSnapshotSyncReport::default();
        };
        let report = binding.sync_with_asset_hub(&mut self.asset_hub);
        if report.overwritten_in_place > 0 {
            self.invalidate_paint();
        }
        if report.released_handles > 0 || report.reset_for_device_lost {
            self.mark(DirtyFlags::PAINT);
        }
        report
    }

    pub fn resolve_preview_source(
        &mut self,
        key: SnapshotCacheKey,
        l2_candidate: Option<ExternalTextureHandle>,
    ) -> ResolvedPreviewTexture {
        if let Some(binding) = self.snapshot_cache_pool.as_mut() {
            return binding.resolve_preview_source(key, l2_candidate, &mut self.asset_hub);
        }
        if let Some(ext_handle) = l2_candidate
            && let Some(slot) = self.asset_hub.query_static_sdr_preview_slot(ext_handle)
        {
            return ResolvedPreviewTexture::L2StaticSdrExternal(slot);
        }
        ResolvedPreviewTexture::L3MetadataFallback
    }

    #[must_use]
    pub fn compute_active_preview_content_revision(
        &self,
        target: &ActivePreviewCaptureTarget,
    ) -> u64 {
        #[inline]
        fn fnv1a_bytes(mut h: u64, bytes: &[u8]) -> u64 {
            for &b in bytes {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0000_0100_0000_01B3);
            }
            h
        }
        #[inline]
        fn fnv1a_u32(h: u64, v: u32) -> u64 {
            fnv1a_bytes(h, &v.to_le_bytes())
        }
        #[inline]
        fn fnv1a_u64(h: u64, v: u64) -> u64 {
            fnv1a_bytes(h, &v.to_le_bytes())
        }
        #[inline]
        fn fnv1a_f32(h: u64, v: f32) -> u64 {
            let bits = if v == 0.0 { 0u32 } else { v.to_bits() };
            fnv1a_u32(h, bits)
        }
        #[inline]
        fn hash_transform(mut h: u64, t: &unbound_gpu::data::GpuTransform) -> u64 {
            for v in t.linear {
                h = fnv1a_f32(h, v);
            }
            for v in t.translation {
                h = fnv1a_f32(h, v);
            }
            h = fnv1a_f32(h, t.scale_hint);
            fnv1a_u32(h, t.flags)
        }
        #[inline]
        fn hash_clip(mut h: u64, c: &unbound_gpu::data::GpuClipNode) -> u64 {
            for v in c.aabb_clip {
                h = fnv1a_f32(h, v);
            }
            for v in c.rounded_clip_0 {
                h = fnv1a_f32(h, v);
            }
            for v in c.rounded_clip_1 {
                h = fnv1a_f32(h, v);
            }
            for v in c.radii_0 {
                h = fnv1a_u32(h, u32::from(v));
            }
            for v in c.radii_1 {
                h = fnv1a_u32(h, u32::from(v));
            }
            for v in c.corner_n {
                h = fnv1a_f32(h, v);
            }
            h
        }
        #[inline]
        fn hash_payload(mut h: u64, p: &unbound_gpu::data::GpuPayload) -> u64 {
            for v in p.p0 {
                h = fnv1a_f32(h, v);
            }
            for v in p.p1 {
                h = fnv1a_f32(h, v);
            }
            for v in p.p2 {
                h = fnv1a_f32(h, v);
            }
            h = fnv1a_f32(h, p.line_width);
            h = fnv1a_u32(h, p.extra);
            fnv1a_u32(h, p.flags)
        }
        #[inline]
        fn hash_primitive_resolved(
            mut h: u64,
            prim: &GpuPrimitiveInstance,
            transforms: &[GpuTransform],
            clips: &[GpuClipNode],
            payloads: &[GpuPayload],
        ) -> u64 {
            h = fnv1a_u32(h, prim.chunk_id[0] as u32);
            h = fnv1a_u32(h, prim.chunk_id[1] as u32);
            h = fnv1a_f32(h, prim.local_pos[0]);
            h = fnv1a_f32(h, prim.local_pos[1]);
            h = fnv1a_f32(h, prim.size[0]);
            h = fnv1a_f32(h, prim.size[1]);
            for r in prim.corner_radii {
                h = fnv1a_u32(h, u32::from(r));
            }
            h = fnv1a_u32(h, u32::from(prim.border_width));
            h = fnv1a_u32(h, u32::from(prim.shadow_blur));
            h = fnv1a_u32(h, prim.fill_token_or_uv);
            h = fnv1a_u32(h, prim.border_token_or_tex);
            h = fnv1a_u32(h, prim.prim_type_and_flags);
            h = fnv1a_u32(h, prim.z_and_opacity);
            h = fnv1a_u32(
                h,
                prim.transform_idx & unbound_gpu::data::TRANSFORM_ANIMATED_BIT,
            );
            let t_idx = (prim.transform_idx & unbound_gpu::data::TRANSFORM_INDEX_MASK) as usize;
            let resolved_t = transforms
                .get(t_idx)
                .copied()
                .unwrap_or(GpuTransform::IDENTITY);
            h = hash_transform(h, &resolved_t);
            if prim.clip_idx != unbound_gpu::data::CLIP_NONE
                && let Some(c) = clips.get(prim.clip_idx as usize)
            {
                h = fnv1a_u32(h, 1);
                h = hash_clip(h, c);
            } else {
                h = fnv1a_u32(h, 0);
            }
            if prim.extra_payload_idx > 0
                && let Some(p) = payloads.get(prim.extra_payload_idx as usize)
            {
                h = fnv1a_u32(h, 1);
                h = hash_payload(h, p);
            } else {
                h = fnv1a_u32(h, 0);
            }
            h
        }

        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let [rx, ry, rw, rh] = target.roi_logical;
        let rx2 = rx + rw;
        let ry2 = ry + rh;

        let (roi_w_bucket, roi_h_bucket) = viewport_to_bucket([rw, rh]);
        h = fnv1a_u32(h, roi_w_bucket);
        h = fnv1a_u32(h, roi_h_bucket);
        if let Some(explicit_rev) = target.content_revision {
            h = fnv1a_u32(h, 0xE1);
            h = fnv1a_u64(h, explicit_rev);
        }

        let prims = &self.collector.primitives;
        let transforms = &self.collector.transforms;
        let clips = &self.collector.clips;
        let payloads = &self.collector.payloads;
        let canvas_count = (self.collector.canvas_primitive_count as usize).min(prims.len());

        let mut matched_canvas = 0u64;
        if canvas_count > 0 {
            let canvas_cam = self.resolved_canvas_gpu_camera();
            let half_w = self.full_viewport.x * 0.5;
            let half_h = self.full_viewport.y * 0.5;
            for prim in &prims[..canvas_count] {
                let x0 = prim.local_pos[0];
                let y0 = prim.local_pos[1];
                let x1 = x0 + prim.size[0];
                let y1 = y0 + prim.size[1];
                let t_idx = (prim.transform_idx & unbound_gpu::data::TRANSFORM_INDEX_MASK) as usize;
                let (mut min_x, mut min_y, mut max_x, mut max_y) = match transforms.get(t_idx) {
                    Some(t) if !t.is_identity() => {
                        let m = t.to_affine();
                        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
                        let mut lo_x = f32::INFINITY;
                        let mut lo_y = f32::INFINITY;
                        let mut hi_x = f32::NEG_INFINITY;
                        let mut hi_y = f32::NEG_INFINITY;
                        for (cx, cy) in corners {
                            let tx = m.m00 * cx + m.m01 * cy + m.tx;
                            let ty = m.m10 * cx + m.m11 * cy + m.ty;
                            lo_x = lo_x.min(tx);
                            lo_y = lo_y.min(ty);
                            hi_x = hi_x.max(tx);
                            hi_y = hi_y.max(ty);
                        }
                        (lo_x, lo_y, hi_x, hi_y)
                    }
                    _ => (x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)),
                };
                let (pad_scale, clip_offset_x, clip_offset_y) = if let Some(cam) = canvas_cam {
                    let zoom = cam.zoom.max(1e-6);
                    let chunk_bx = (prim.chunk_id[0] - cam.chunk[0]) as f32 * 4096.0 - cam.local[0];
                    let chunk_by = (prim.chunk_id[1] - cam.chunk[1]) as f32 * 4096.0 - cam.local[1];
                    min_x = (chunk_bx + min_x) * zoom + half_w;
                    min_y = (chunk_by + min_y) * zoom + half_h;
                    max_x = (chunk_bx + max_x) * zoom + half_w;
                    max_y = (chunk_by + max_y) * zoom + half_h;
                    (zoom, chunk_bx, chunk_by)
                } else {
                    let bx = prim.chunk_id[0] as f32 * 4096.0;
                    let by = prim.chunk_id[1] as f32 * 4096.0;
                    min_x += bx;
                    min_y += by;
                    max_x += bx;
                    max_y += by;
                    (1.0, bx, by)
                };
                if prim.clip_idx != unbound_gpu::data::CLIP_NONE
                    && let Some(clip) = clips.get(prim.clip_idx as usize)
                {
                    let (cmin_x, cmin_y, cmax_x, cmax_y) = if canvas_cam.is_some() {
                        (
                            (clip_offset_x + clip.aabb_clip[0]) * pad_scale + half_w,
                            (clip_offset_y + clip.aabb_clip[1]) * pad_scale + half_h,
                            (clip_offset_x + clip.aabb_clip[2]) * pad_scale + half_w,
                            (clip_offset_y + clip.aabb_clip[3]) * pad_scale + half_h,
                        )
                    } else {
                        (
                            clip_offset_x + clip.aabb_clip[0],
                            clip_offset_y + clip.aabb_clip[1],
                            clip_offset_x + clip.aabb_clip[2],
                            clip_offset_y + clip.aabb_clip[3],
                        )
                    };
                    min_x = min_x.max(cmin_x);
                    min_y = min_y.max(cmin_y);
                    max_x = max_x.min(cmax_x);
                    max_y = max_y.min(cmax_y);
                    if max_x <= min_x || max_y <= min_y {
                        continue;
                    }
                }
                let pad = if prim.shadow_blur != 0 {
                    64.0 * pad_scale
                } else if prim.border_width != 0 {
                    8.0 * pad_scale
                } else {
                    0.0
                };
                if max_x + pad <= rx
                    || min_x - pad >= rx2
                    || max_y + pad <= ry
                    || min_y - pad >= ry2
                {
                    continue;
                }
                matched_canvas = matched_canvas.wrapping_add(1);
                h = hash_primitive_resolved(h, prim, transforms, clips, payloads);
            }
            if matched_canvas > 0
                && let Some(cam) = canvas_cam
            {
                h = fnv1a_u32(h, cam.chunk[0] as u32);
                h = fnv1a_u32(h, cam.chunk[1] as u32);
                h = fnv1a_f32(h, cam.local[0]);
                h = fnv1a_f32(h, cam.local[1]);
                h = fnv1a_f32(h, cam.zoom);
            }
        }
        h = fnv1a_u64(h, matched_canvas);

        let mut matched_ui = 0u64;
        for prim in &prims[canvas_count..] {
            let z = (prim.z_and_opacity >> 16) as u16;
            if target.max_z_cutoff.is_some_and(|cutoff| z >= cutoff) {
                continue;
            }
            let x0 = prim.chunk_id[0] as f32 * 4096.0 + prim.local_pos[0];
            let y0 = prim.chunk_id[1] as f32 * 4096.0 + prim.local_pos[1];
            let x1 = x0 + prim.size[0];
            let y1 = y0 + prim.size[1];
            let t_idx = (prim.transform_idx & unbound_gpu::data::TRANSFORM_INDEX_MASK) as usize;
            let (min_x, min_y, max_x, max_y) = match transforms.get(t_idx) {
                Some(t) if !t.is_identity() => {
                    let m = t.to_affine();
                    let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
                    let mut lo_x = f32::INFINITY;
                    let mut lo_y = f32::INFINITY;
                    let mut hi_x = f32::NEG_INFINITY;
                    let mut hi_y = f32::NEG_INFINITY;
                    for (cx, cy) in corners {
                        let tx = m.m00 * cx + m.m01 * cy + m.tx;
                        let ty = m.m10 * cx + m.m11 * cy + m.ty;
                        lo_x = lo_x.min(tx);
                        lo_y = lo_y.min(ty);
                        hi_x = hi_x.max(tx);
                        hi_y = hi_y.max(ty);
                    }
                    (lo_x, lo_y, hi_x, hi_y)
                }
                _ => (x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)),
            };
            let pad = if prim.shadow_blur != 0 {
                64.0
            } else if prim.border_width != 0 {
                8.0
            } else {
                0.0
            };
            if max_x + pad <= rx || min_x - pad >= rx2 || max_y + pad <= ry || min_y - pad >= ry2 {
                continue;
            }
            matched_ui = matched_ui.wrapping_add(1);
            h = hash_primitive_resolved(h, prim, transforms, clips, payloads);
        }
        h = fnv1a_u64(h, matched_ui);

        let mut matched_backdrops = 0u64;
        for b in &self.backdrops {
            if target.max_z_cutoff.is_some_and(|cutoff| b.z >= cutoff) {
                continue;
            }
            let bx0 = b.rect.origin.x;
            let by0 = b.rect.origin.y;
            let bx1 = bx0 + b.rect.size.x;
            let by1 = by0 + b.rect.size.y;
            if bx1 <= rx || bx0 >= rx2 || by1 <= ry || by0 >= ry2 {
                continue;
            }
            matched_backdrops = matched_backdrops.wrapping_add(1);
            h = fnv1a_u32(h, u32::from(b.z));
            h = fnv1a_f32(h, bx0);
            h = fnv1a_f32(h, by0);
            h = fnv1a_f32(h, b.rect.size.x);
            h = fnv1a_f32(h, b.rect.size.y);
            h = fnv1a_f32(h, b.blur);
            for v in b.corner_radii {
                h = fnv1a_f32(h, v);
            }
            if let Some(tint) = b.tint_color {
                h = fnv1a_u32(h, 1);
                for v in tint {
                    h = fnv1a_f32(h, v);
                }
            } else {
                h = fnv1a_u32(h, 0);
            }
            h = fnv1a_f32(h, b.opacity);
        }
        h = fnv1a_u64(h, matched_backdrops);

        let mut matched_viewports = 0u64;
        for entry in &self.custom_viewport_last_entries {
            let vx0 = entry.logical_rect.origin.x;
            let vy0 = entry.logical_rect.origin.y;
            let vx1 = vx0 + entry.logical_rect.size.x;
            let vy1 = vy0 + entry.logical_rect.size.y;
            if vx1 <= rx || vx0 >= rx2 || vy1 <= ry || vy0 >= ry2 {
                continue;
            }
            matched_viewports = matched_viewports.wrapping_add(1);
            h = fnv1a_u64(h, entry.viewport_id.0);
            h = fnv1a_f32(h, vx0);
            h = fnv1a_f32(h, vy0);
            h = fnv1a_f32(h, entry.logical_rect.size.x);
            h = fnv1a_f32(h, entry.logical_rect.size.y);
            if let Some((pw, ph)) = entry.physical_size {
                h = fnv1a_u32(h, pw);
                h = fnv1a_u32(h, ph);
            }
            h = fnv1a_f32(h, entry.render_scale);
        }
        if matched_viewports > 0 {
            h = fnv1a_u64(h, matched_viewports);
            h = fnv1a_u64(h, self.active_preview_custom_viewport_epoch);
        }

        if target.active_playback {
            let video_metrics = self.asset_hub.video_surface_metrics();
            if video_metrics.active_surfaces > 0 {
                h = fnv1a_u64(h, video_metrics.frame_upload_count);
            }
        }

        h
    }

    pub fn maintain_snapshot_cache_pool_before_present(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
    ) {
        let Some(pool) = self.snapshot_cache_pool.as_ref().map(|b| b.pool().clone()) else {
            return;
        };
        pool.flush_retired_to_renderer(renderer);

        let vp_logical = [self.full_viewport.x, self.full_viewport.y];
        let vp_bucket = viewport_to_bucket(vp_logical);
        if self
            .snapshot_last_viewport_bucket
            .is_some_and(|prev| prev != vp_bucket)
        {
            let _ = pool.on_viewport_resized(vp_logical);
            renderer.purge_snapshot_recycle_pool();
        }
        self.snapshot_last_viewport_bucket = Some(vp_bucket);

        let dpi_scale = self.ctx.effective_scale();
        let dpi_bucket = dpi_scale_to_bucket(dpi_scale);
        if self
            .snapshot_last_dpi_bucket
            .is_some_and(|prev| prev != dpi_bucket)
        {
            let _ = pool.on_dpi_changed(dpi_scale);
        }
        self.snapshot_last_dpi_bucket = Some(dpi_bucket);

        let purge_epoch = pool.purge_epoch();
        if purge_epoch != self.snapshot_pool_last_observed_purge_epoch {
            self.snapshot_pool_last_observed_purge_epoch = purge_epoch;
            renderer.purge_snapshot_recycle_pool();
            self.active_preview_scheduler.clear_pending_trailing();
            self.snapshot_pool_suppress_auto_capture_this_frame = true;
        }

        let effective_budget = pool.effective_max_bytes();
        if effective_budget == 0 {
            self.snapshot_pool_suppress_auto_capture_this_frame = true;
            if self.snapshot_pool_last_observed_effective_budget != 0
                || renderer.snapshot_recycle_and_scratch_bytes() > 0
            {
                renderer.purge_snapshot_recycle_pool();
            }
        }
        self.snapshot_pool_last_observed_effective_budget = effective_budget;
    }

    #[must_use]
    pub fn should_request_redraw_after_snapshot_commit(&self, key: SnapshotCacheKey) -> bool {
        if self
            .active_preview_capture_targets
            .iter()
            .any(|target| target.active_key == key && target.hovering_active_tab)
        {
            return true;
        }
        self.snapshot_cache_pool
            .as_ref()
            .is_some_and(|binding| binding.has_bound_key(key))
    }

    pub(crate) fn on_snapshot_pool_device_lost(&mut self) {
        self.pending_post_frame_roi_capture = None;
        self.completed_post_frame_roi_capture = None;
        self.active_preview_scheduler.reset();
        if let Some(binding) = self.snapshot_cache_pool.as_mut() {
            binding.on_device_lost();
            self.snapshot_pool_last_observed_purge_epoch = binding.pool().purge_epoch();
        }
    }

    pub(crate) fn on_snapshot_pool_device_recovered(&mut self) {
        if let Some(binding) = self.snapshot_cache_pool.as_ref() {
            binding.pool().on_device_recovered();
        }
    }

    #[must_use]
    pub fn is_tree_row_label_truncated(&self, tree_key: u64, row_key: u64) -> bool {
        self.widget_state
            .borrow()
            .get::<TreeViewScrollSync>(tree_key)
            .is_some_and(|sync| sync.truncated_row_labels.contains(&row_key))
    }

    pub(crate) fn now_ms(&self) -> u64 {
        millis(Duration::from_secs_f64(self.time.max(0.0)))
    }

    #[must_use]
    pub fn state(&self) -> &A::State {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut A::State {
        &mut self.state
    }

    #[must_use]
    pub fn application(&self) -> &A {
        &self.app
    }

    pub fn application_mut(&mut self) -> &mut A {
        &mut self.app
    }

    pub fn application_and_state_mut(&mut self) -> (&mut A, &mut A::State) {
        (&mut self.app, &mut self.state)
    }

    pub fn application_state_and_context_mut(
        &mut self,
    ) -> (&mut A, &mut A::State, &mut AppContext) {
        (&mut self.app, &mut self.state, &mut self.ctx)
    }

    #[must_use]
    pub fn collect_capability_registrar(&self) -> CapabilityRegistrar {
        let mut registrar = CapabilityRegistrar::new();
        for spec in self.app.capabilities() {
            registrar.register_spec(spec);
        }
        self.app.register_capabilities(&mut registrar);
        registrar
    }

    pub fn dispatch_capability(
        &mut self,
        method: &str,
        params: serde_json::Value,
        ctx: &crate::capability::InvocationContext,
    ) -> crate::capability::CapabilityResult {
        match method {
            CAPABILITY_APP_VERSION => {
                let info = self.app.app_version_info().unwrap_or_default();
                serde_json::to_value(info).map_err(|err| {
                    crate::capability::CapabilityError::internal(format!(
                        "failed to serialize app version info: {err}"
                    ))
                })
            }
            CAPABILITY_APP_HEALTH => {
                let custom = self.app.on_health_check(&self.state, &self.ctx);
                let snapshot = AppHealthSnapshot::ok(0, self.frame_count, 1, false, custom);
                serde_json::to_value(snapshot).map_err(|err| {
                    crate::capability::CapabilityError::internal(format!(
                        "failed to serialize app health snapshot: {err}"
                    ))
                })
            }
            CAPABILITY_APP_GRACEFUL_EXIT => {
                let reason = params
                    .get("reason")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned);
                match self.app.on_graceful_exit(&mut self.state, &mut self.ctx) {
                    GracefulExitDecision::Allow => {
                        self.exit_app();
                        Ok(serde_json::json!({
                            "accepted": true,
                            "exiting": true,
                            "reason": reason,
                        }))
                    }
                    GracefulExitDecision::Deny(err) => Err(err),
                }
            }
            _ => self
                .app
                .on_capability(&mut self.state, method, params, ctx, &mut self.ctx),
        }
    }

    pub fn tick(&mut self, dt: f32) -> DirtyFlags {
        self.tick_with_clock(dt, dt)
    }

    pub fn tick_with_clock(&mut self, anim_dt: f32, clock_dt: f32) -> DirtyFlags {
        let tick_started = Instant::now();
        let anim_dirty = self.advance_with_clock(anim_dt, clock_dt);
        let exploded_tick = self
            .exploded_view
            .tick_with_policy(anim_dt, self.ctx.motion_policy);
        if exploded_tick.changed {
            if exploded_tick.exited {
                self.router.set_exploded_resolver(None);
                self.inspector.devtools_mut().exploded_view_active = false;
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
            } else {
                self.sync_exploded_router_resolver();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
        }
        let timer_dirty = self.poll_timers();
        let mut shortcut_dirty = DirtyFlags::NONE;
        if !self.shortcut_engine.bindings().is_empty() {
            let locked_pt = self
                .locked_pointer_target
                .as_ref()
                .map(|(_, target)| target.clone());
            let ctx_owned = self.collect_shortcut_contexts_with_pointer(locked_pt.as_ref());
            let ctx_refs: Vec<&str> = ctx_owned.iter().map(String::as_str).collect();
            let mut matches = self
                .shortcut_engine
                .process(ShortcutInputEvent::Tick { now: self.time }, &ctx_refs);
            if self.has_active_direct_manipulation_capture() {
                matches.retain(|m| {
                    !(m.phase == TriggerPhase::Hold
                        && matches!(m.chord.key, unbound_input::InputKey::Mouse(_)))
                });
            }
            let mut cancel_dirty = DirtyFlags::NONE;
            if matches.iter().any(|m| {
                m.phase == TriggerPhase::Hold
                    && matches!(m.chord.key, unbound_input::InputKey::Mouse(_))
            }) {
                if let Some(btn) = self.resolve_consumed_mouse_button(&matches) {
                    self.shortcut_consumed_pointer_button = Some(btn);
                }
                let cancelled = self.router.cancel();
                self.sync_router_context();
                if let Some(ev) = cancelled {
                    cancel_dirty = self.reduce_pointer(ev);
                }
            }
            shortcut_dirty = cancel_dirty
                .merge(self.dispatch_shortcut_matches_with_pointer(matches, locked_pt.as_ref()));
        }
        let mut readonly_tick_dirty = DirtyFlags::NONE;
        let dt_ms = (clock_dt.max(0.0) * 1000.0).round() as u32;
        if dt_ms > 0 {
            let copy_feedback_targets: Vec<(u64, u8)> = self
                .mounted_widgets
                .iter()
                .filter_map(|(&k, (_, w))| {
                    let any = w.as_any();
                    if any.is::<unbound_widgets::ReadOnlyInputDesc>() {
                        Some((k, 0))
                    } else if any.is::<unbound_widgets::AlertDesc>()
                        || any.is::<unbound_widgets::ToastEntry>()
                        || any.is::<unbound_widgets::BannerDesc>()
                    {
                        Some((k, 1))
                    } else if any.is::<unbound_widgets::notice::NoticeEntry>()
                        || any.is::<crate::notice_host::ManagedNoticeCardWidget>()
                    {
                        Some((k, 3))
                    } else {
                        None
                    }
                })
                .collect();
            if !copy_feedback_targets.is_empty() {
                let mut store = self.widget_state.borrow_mut();
                for (k, kind) in copy_feedback_targets {
                    let changed = match kind {
                        0 => store
                            .get_mut::<unbound_widgets::ReadOnlyInputState>(k)
                            .is_some_and(|st| st.tick(dt_ms)),
                        1 => store
                            .get_mut::<unbound_widgets::NoticeCopyState>(k)
                            .is_some_and(|st| st.tick(dt_ms)),
                        3 => store
                            .get_mut::<unbound_widgets::notice::NoticeWidgetState>(k)
                            .is_some_and(|st| st.copy_state.tick(dt_ms)),
                        _ => false,
                    };
                    if changed {
                        readonly_tick_dirty = readonly_tick_dirty.merge(DirtyFlags::PAINT);
                    }
                }
            }
        }
        let tick_dirty = self.dispatch(AppEvent::Tick { dt: anim_dt });
        if anim_dt > 0.0 {
            self.last_tick_app_animating = tick_dirty != DirtyFlags::NONE;
        }
        self.last_frame_cpu_timing.tick_ms = tick_started.elapsed().as_secs_f32() * 1000.0;
        anim_dirty
            .merge(timer_dirty)
            .merge(tick_dirty)
            .merge(shortcut_dirty)
            .merge(readonly_tick_dirty)
    }

    #[must_use]
    pub fn context(&self) -> &AppContext {
        &self.ctx
    }

    #[must_use]
    pub const fn cursor(&self) -> CursorKind {
        self.ctx.cursor
    }

    #[must_use]
    pub fn clipboard_get(&self) -> Option<String> {
        self.ctx.clipboard_get()
    }

    pub fn clipboard_set(&self, text: &str) {
        self.ctx.clipboard_set(text);
    }

    pub fn clipboard_clear(&self) {
        self.ctx.clipboard_clear();
    }

    pub fn try_clipboard_get(&self) -> Result<Option<String>, String> {
        self.ctx.try_clipboard_get()
    }

    pub fn try_clipboard_set(&self, text: &str) -> Result<(), String> {
        self.ctx.try_clipboard_set(text)
    }

    pub fn try_clipboard_clear(&self) -> Result<(), String> {
        self.ctx.try_clipboard_clear()
    }

    pub fn try_clipboard_get_image_rgba(&self) -> Result<Option<(u32, u32, Vec<u8>)>, String> {
        self.ctx.try_clipboard_get_image_rgba()
    }

    pub fn try_clipboard_set_image_rgba(
        &self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), String> {
        self.ctx.try_clipboard_set_image_rgba(width, height, rgba)
    }

    #[must_use]
    pub fn inspect_geometry(&self) -> (unbound_headless::Frame, unbound_headless::Report) {
        let frame = inspector::capture_frame(&self.world, self.ctx.viewport);
        let report = unbound_headless::Harness::run(&frame);
        (frame, report)
    }

    #[must_use]
    pub fn inspect_a11y_gaps(&self) -> Vec<InspectDiagnostic> {
        inspector::collect_a11y_gap_diagnostics(&self.world, self.semantics())
    }

    #[must_use]
    pub fn inspect_all_diagnostics(&self) -> Vec<InspectDiagnostic> {
        let (_frame, report) = self.inspect_geometry();
        let mut diagnostics = Self::convert_geometry_diagnostics(&report);
        diagnostics.extend(self.inspect_a11y_gaps());
        diagnostics.sort_by(|a, b| a.rule.cmp(&b.rule).then_with(|| a.node.cmp(&b.node)));
        diagnostics
    }

    #[must_use]
    pub(crate) fn convert_geometry_diagnostics(
        report: &unbound_headless::Report,
    ) -> Vec<InspectDiagnostic> {
        report
            .diagnostics
            .iter()
            .map(|diag| InspectDiagnostic {
                rule: diag.rule.name().to_owned(),
                node: diag.node,
                source: format!("{}:{}", diag.loc.file, diag.loc.line),
                path: diag.path.clone(),
                rect: [
                    diag.rect.origin.x,
                    diag.rect.origin.y,
                    diag.rect.origin.x + diag.rect.size.x,
                    diag.rect.origin.y + diag.rect.size.y,
                ],
                chain: diag.chain.clone(),
                message: diag.message.clone(),
            })
            .collect()
    }

    pub fn context_mut(&mut self) -> &mut AppContext {
        &mut self.ctx
    }

    #[must_use]
    pub const fn motion_policy(&self) -> unbound_anim::MotionPolicy {
        self.ctx.motion_policy
    }

    pub fn apply_motion_settings(&mut self, settings: &unbound_theme::MotionSettings) {
        let policy = settings.resolve_policy(unbound_platform::prefers_reduced_motion());
        self.set_motion_policy(policy);
    }

    pub fn set_motion_policy(&mut self, policy: unbound_anim::MotionPolicy) {
        let clamped = unbound_anim::MotionPolicy::with_categories(
            policy.enabled,
            policy.reduced_motion,
            policy.speed_scale,
            policy.categories,
        );
        if self.ctx.motion_policy != clamped {
            self.ctx.motion_policy = clamped;
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::PAINT;
        }
    }

    pub fn set_reduced_motion(&mut self, reduced_motion: bool) {
        let mut policy = self.ctx.motion_policy;
        policy.reduced_motion = reduced_motion;
        self.set_motion_policy(policy);
    }

    #[must_use]
    pub const fn loading_feedback_policy(&self) -> unbound_theme::LoadingFeedbackPolicy {
        self.ctx.loading_feedback_policy
    }

    pub fn apply_loading_feedback_settings(
        &mut self,
        settings: &unbound_theme::LoadingFeedbackSettings,
    ) {
        self.set_loading_feedback_policy(settings.resolve_policy());
    }

    pub fn set_loading_feedback_policy(&mut self, policy: unbound_theme::LoadingFeedbackPolicy) {
        let normalized = policy.normalized();
        if self.ctx.loading_feedback_policy != normalized {
            self.ctx.loading_feedback_policy = normalized;
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::PAINT;
        }
    }

    fn sync_drag_guard_config_from_context(&mut self) {
        if let Some(config) = self.ctx.take_pending_drag_guard_config() {
            self.drag_guard.set_config(config);
        }
    }

    pub fn set_select_open(&mut self, key: u64, open: bool) {
        self.ctx.set_select_open(key, open);
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::ALL;
    }

    pub fn set_canvas_camera(&mut self, camera: Option<CanvasCamera2D>) {
        self.ctx.canvas_camera = camera;
    }

    #[must_use]
    pub const fn canvas_camera(&self) -> Option<CanvasCamera2D> {
        self.ctx.canvas_camera
    }

    #[must_use]
    pub fn active_canvas_camera(&self) -> Option<CanvasCamera2D> {
        self.ctx.canvas_camera.map(|mut cam| {
            if !cam.dpi_scale.is_finite()
                || cam.dpi_scale <= 0.0
                || (cam.dpi_scale - 1.0).abs() < f32::EPSILON
            {
                cam.dpi_scale = self.ctx.effective_scale();
            }
            cam
        })
    }

    #[must_use]
    pub fn resolved_canvas_gpu_camera(&self) -> Option<unbound_gpu::Camera> {
        self.active_canvas_camera().map(|cam| cam.to_gpu_camera())
    }

    #[must_use]
    pub fn scene(&self) -> &SceneCollector {
        &self.collector
    }

    #[must_use]
    pub fn compare_diff_params(&self) -> &[unbound_gpu::GpuCompareDiffParams] {
        &self.compare_diff_params
    }

    pub fn sync_renderer_compare_diff_params(&self, renderer: &mut unbound_gpu::Renderer) {
        crate::sync_scene_compare_diff_params(renderer, &self.compare_diff_params);
    }

    pub fn scene_mut(&mut self) -> &mut SceneCollector {
        &mut self.collector
    }

    #[must_use]
    pub fn semantics(&self) -> &unbound_a11y::Semantics {
        &self.collector.semantics
    }

    #[must_use]
    pub fn semantics_mut(&mut self) -> &mut unbound_a11y::Semantics {
        &mut self.collector.semantics
    }

    pub fn take_accessibility_update(&mut self) -> Option<accesskit::TreeUpdate> {
        let root = self.collector.semantics.root();
        self.collector.semantics.get(root)?;
        self.collector.semantics.take_update()
    }

    fn apply_semantic_intents(&mut self) {
        if self.semantic_intents.is_empty() {
            return;
        }
        for (&key, intent) in self.semantic_intents.iter() {
            let Some(node_id) = self.node_keys.get(&key).copied() else {
                continue;
            };
            let rect = self
                .world
                .get(node_id)
                .map(|node| node.world_rect)
                .unwrap_or(Rect::ZERO);
            let existing = self.collector.semantics.get(key).cloned();
            let mut node = existing.unwrap_or_default();
            intent.apply(&mut node);
            if node.role == Role::Unknown {
                node.role = Role::GenericContainer;
            }
            node.bounds = rect;
            self.collector.upsert_semantic(key, node);
        }
    }

    fn apply_semantic_regions(&mut self) {
        if self.semantic_regions.is_empty() {
            return;
        }
        let sem_root = self.collector.semantics.root();
        for (host_node_id, region) in &self.semantic_regions {
            if region.key == 0 || region.key == sem_root {
                continue;
            }
            let resolved_bounds = match region.space {
                SemanticRegionSpace::Viewport => region.bounds,
                SemanticRegionSpace::ParentLocal => {
                    let origin = host_node_id
                        .and_then(|nid| self.world.get(nid))
                        .map_or(Vec2::ZERO, |n| n.world_rect.origin);
                    Rect::new(
                        origin.x + region.bounds.origin.x,
                        origin.y + region.bounds.origin.y,
                        region.bounds.size.x,
                        region.bounds.size.y,
                    )
                }
            };
            let resolved_parent = match region.parent_key {
                Some(pk)
                    if pk != region.key
                        && (pk == sem_root || self.collector.semantics.get(pk).is_some()) =>
                {
                    pk
                }
                _ => {
                    let mut cursor = *host_node_id;
                    let mut found = sem_root;
                    let mut guard = 0usize;
                    while let Some(nid) = cursor {
                        guard += 1;
                        if guard > unbound_a11y::MAX_TREE_DEPTH {
                            break;
                        }
                        let Some(data) = self.world.get(nid) else {
                            break;
                        };
                        if data.desc.key != 0
                            && data.desc.key != region.key
                            && self.collector.has_semantic_node(data.desc.key)
                        {
                            found = data.desc.key;
                            break;
                        }
                        cursor = self.world.get(data.parent).map(|_| data.parent);
                    }
                    found
                }
            };
            let node = region.to_a11y_node(resolved_bounds);
            self.collector.upsert_semantic(region.key, node);
            self.collector
                .semantics
                .reparent(region.key, resolved_parent);
        }
    }

    #[must_use]
    pub fn last_diff(&self) -> &SceneDiff {
        &self.diff
    }

    #[must_use]
    pub fn dirty(&self) -> DirtyFlags {
        self.dirty.merge(self.ctx.pending_dirty())
    }

    #[must_use]
    pub fn has_pending_dirty(&self) -> bool {
        self.dirty.bits() != 0
            || self.ctx.pending_dirty().bits() != 0
            || self.force_rebuild
            || self.asset_hub.has_pending_external_redraw()
    }

    pub fn invalidate(&mut self) {
        self.dirty = self.dirty.merge(DirtyFlags::ALL);
        self.force_rebuild = true;
    }

    #[must_use]
    pub const fn needs_full_rebuild(&self) -> bool {
        self.force_rebuild
    }

    pub fn invalidate_paint(&mut self) {
        self.dirty = self.dirty.merge(DirtyFlags::PAINT);
        self.only_builtin_anim_dirty = false;
    }

    #[must_use]
    pub const fn last_damage_rect(&self) -> Option<unbound_gpu::damage::DamageRect> {
        self.last_damage_rect
    }

    #[must_use]
    pub const fn last_cpu_redraw_tier(&self) -> CpuRedrawTier {
        self.last_cpu_redraw_tier
    }

    #[must_use]
    pub const fn tier1_zero_layout_frames(&self) -> u64 {
        self.tier1_zero_layout_frames
    }

    #[must_use]
    pub const fn tier2_direct_patch_frames(&self) -> u64 {
        self.tier2_direct_patch_frames
    }

    #[must_use]
    pub const fn tier2_fallback_count(&self) -> u64 {
        self.tier2_fallback_count
    }

    #[must_use]
    pub const fn hit_router_skipped_frames(&self) -> u64 {
        self.hit_router_skipped_frames
    }

    #[must_use]
    pub fn memo_stats(&self) -> MemoStats {
        self.memo_cache.stats()
    }

    #[must_use]
    pub fn is_drag_or_hover_active(&self) -> bool {
        self.has_active_pointer_interaction()
            || self.outbound_drag_active
            || self.external_drag_hover_active
            || self.drag_arbitrator.active() != unbound_workspace::ActiveDragKind::None
            || self.drag_proxy_content.is_some()
    }

    pub fn set_modifiers(&mut self, modifiers: Modifiers) {
        let _ = self.notify_modifiers_changed(modifiers);
    }

    pub fn notify_modifiers_changed(&mut self, modifiers: Modifiers) -> DirtyFlags {
        self.notify_modifiers_changed_with_active_drag(modifiers, false)
    }

    pub fn notify_modifiers_changed_with_active_drag(
        &mut self,
        modifiers: Modifiers,
        host_drag_active: bool,
    ) -> DirtyFlags {
        if self.current_modifiers == modifiers && self.ctx.modifiers == modifiers {
            return DirtyFlags::NONE;
        }
        self.current_modifiers = modifiers;
        self.ctx.modifiers = modifiers;
        if !(host_drag_active || self.is_drag_or_hover_active()) {
            return DirtyFlags::NONE;
        }
        let flags = self
            .dispatch(AppEvent::ModifiersChanged { modifiers })
            .merge(DirtyFlags::PAINT);
        self.mark(flags);
        flags
    }

    #[must_use]
    pub fn viewport_slot(&self, id: unbound_gpu::ViewportId) -> Option<u32> {
        self.custom_viewport_slots.get(&id).copied()
    }

    pub fn commit_viewport_slot(&mut self, id: unbound_gpu::ViewportId, slot: Option<u32>) {
        let prev = self.custom_viewport_slots.get(&id).copied();
        match slot {
            Some(s) => {
                self.custom_viewport_slots.insert(id, s);
                self.ctx.custom_viewport_slots.insert(id, s);
            }
            None => {
                self.custom_viewport_slots.remove(&id);
                self.ctx.custom_viewport_slots.remove(&id);
            }
        }
        if prev != slot {
            self.mark(DirtyFlags::PAINT);
        }
    }

    pub fn invalidate_all_viewport_slots(&mut self) {
        if !self.custom_viewport_slots.is_empty() {
            self.custom_viewport_slots.clear();
            self.ctx.custom_viewport_slots.clear();
            self.mark(DirtyFlags::PAINT);
        } else if !self.ctx.custom_viewport_slots.is_empty() {
            self.ctx.custom_viewport_slots.clear();
        }
    }

    pub fn record_viewport_pass_dispatches(&mut self, count: u32) {
        self.custom_viewport_pending_dispatches = self
            .custom_viewport_pending_dispatches
            .saturating_add(count);
    }

    pub fn set_viewport_render_scale(&mut self, id: unbound_gpu::ViewportId, render_scale: f32) {
        let clamped = unbound_gpu::clamp_render_scale(render_scale);
        let prev = self
            .custom_viewport_render_scale_overrides
            .insert(id, clamped);
        if prev.is_none_or(|old| (old - clamped).abs() > 1e-6) {
            self.custom_viewport_scale_dirty = true;
        }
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
        self.mark(DirtyFlags::PAINT);
    }

    pub fn unregister_viewport_pass(&mut self, id: unbound_gpu::ViewportId) {
        self.pending_viewport_pass_ops
            .push(ViewportPassOp::Unregister { id });
        self.mark(DirtyFlags::PAINT);
    }

    pub(crate) fn drain_viewport_pass_ops(&mut self) -> Vec<ViewportPassOp> {
        core::mem::take(&mut self.pending_viewport_pass_ops)
    }

    pub fn apply_pending_viewport_pass_ops(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
    ) -> Result<bool, unbound_gpu::GpuError> {
        self.collect_custom_viewport_requests();
        let ops = self.drain_viewport_pass_ops();
        let mut slot_changed = false;
        for op in ops {
            match op {
                ViewportPassOp::RegisterFactory { id, factory } => {
                    let pass = factory();
                    let slot = renderer.register_viewport_pass(pass)?;
                    if self.viewport_slot(id) != Some(slot) {
                        slot_changed = true;
                    }
                    self.commit_viewport_slot(id, Some(slot));
                }
                ViewportPassOp::Unregister { id } => {
                    if self.viewport_slot(id).is_some() {
                        slot_changed = true;
                    }
                    self.commit_viewport_slot(id, None);
                    renderer.unregister_viewport_pass(id)?;
                }
            }
        }
        Ok(slot_changed)
    }

    fn collect_custom_viewport_requests(&mut self) {
        if !self.ctx.pending_viewport_render_scales.is_empty() {
            let scales = core::mem::take(&mut self.ctx.pending_viewport_render_scales);
            for (id, render_scale) in scales {
                self.set_viewport_render_scale(id, render_scale);
            }
        }
        if !self.ctx.pending_viewport_pass_ops.is_empty() {
            let ops = core::mem::take(&mut self.ctx.pending_viewport_pass_ops);
            self.pending_viewport_pass_ops.extend(ops);
            self.mark(DirtyFlags::PAINT);
        }
    }

    #[must_use]
    pub const fn local_hover(&self) -> &LocalHoverState {
        &self.local_hover
    }

    #[must_use]
    pub fn avoidance_session(&self) -> &crate::avoidance_session::AvoidanceSession {
        &self.avoidance_session
    }

    pub fn avoidance_session_mut(&mut self) -> &mut crate::avoidance_session::AvoidanceSession {
        &mut self.avoidance_session
    }

    #[must_use]
    pub fn drag_barrier_snapshot(
        &self,
        layer: unbound_widgets::avoidance::AvoidanceLayerId,
        exclude_id: Option<u64>,
    ) -> crate::avoidance_session::DragBarrierSnapshot {
        self.avoidance_session
            .drag_barrier_snapshot(layer, exclude_id)
    }

    pub fn set_viewport_resizing(&mut self, resizing: bool) {
        let was_resizing = self.avoidance_session.is_resizing();
        self.avoidance_session.set_resizing(resizing);
        if resizing {
            self.resize_settle_deadline_ms = Some(self.now_ms().saturating_add(180));
        } else {
            self.resize_settle_deadline_ms = None;
            if was_resizing {
                self.force_rebuild = true;
                self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
        }
    }

    #[must_use]
    pub const fn last_frame_split_z_tiers(&self) -> usize {
        self.last_frame_split_z_tiers
    }

    #[must_use]
    pub fn last_frame_layer_tier_overflows(&self) -> &[LayerTierOverflowRecord] {
        self.collector.layer_tier_overflows()
    }

    pub fn finish_outbound_drag_handoff(&mut self) {
        self.outbound_drag_active = false;
    }

    #[must_use]
    pub const fn is_outbound_drag_active(&self) -> bool {
        self.outbound_drag_active
    }

    pub fn key(&mut self, key: AppKey, pressed: bool, modifiers: Modifiers) -> DirtyFlags {
        self.key_with_repeat(key, pressed, modifiers, false)
    }

    fn is_node_within_subtree(&self, node_key: u64, ancestor_key: u64) -> bool {
        if node_key == ancestor_key {
            return true;
        }
        let owner_key = self.hit_owners.get(&node_key).copied();
        if owner_key == Some(ancestor_key) {
            return true;
        }
        let target_node_id = self
            .node_keys
            .get(&ancestor_key)
            .copied()
            .or_else(|| self.world.find_key(ancestor_key));
        let mut curr_id = self
            .node_keys
            .get(&node_key)
            .copied()
            .or_else(|| owner_key.and_then(|k| self.node_keys.get(&k).copied()))
            .or_else(|| self.world.find_key(node_key))
            .or_else(|| owner_key.and_then(|k| self.world.find_key(k)));
        for _ in 0..MAX_BUBBLE_DEPTH {
            let Some(id) = curr_id else {
                break;
            };
            if target_node_id == Some(id) {
                return true;
            }
            let Some(data) = self.world.get(id) else {
                break;
            };
            if data.desc.key == ancestor_key {
                return true;
            }
            if data.parent == id {
                break;
            }
            curr_id = Some(data.parent);
        }
        false
    }

    pub fn text(&mut self, text: impl Into<String>) -> DirtyFlags {
        let text = text.into();
        if keyboard_dispatch::should_suppress_space_text(self.pressed_key_session, &text) {
            return DirtyFlags::NONE;
        }
        if let Some(flags) = self.handle_devtools_text(&text) {
            return flags;
        }
        let blink_flags = self.reset_caret_blink_on_interaction();
        self.dispatch(AppEvent::Text { text }).merge(blink_flags)
    }

    pub fn file_hover(&mut self, paths: Vec<std::path::PathBuf>) -> DirtyFlags {
        self.file_hover_with(paths, None, Modifiers::default())
    }

    pub fn file_hover_at(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Vec2,
        modifiers: Modifiers,
    ) -> DirtyFlags {
        self.file_hover_with(paths, Some(pos), modifiers)
    }

    pub fn file_hover_with(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Option<Vec2>,
        modifiers: Modifiers,
    ) -> DirtyFlags {
        if self.window_content_overlay.blocks_workspace_file_drop() {
            return DirtyFlags::NONE;
        }
        self.external_drag_hover_active = true;
        let _ = self.cancel_active_panel_stack_drag();
        self.current_modifiers = modifiers;
        self.ctx.modifiers = modifiers;
        self.dispatch(AppEvent::FileHover {
            paths,
            pos,
            modifiers,
        })
    }

    pub fn file_drop(&mut self, paths: Vec<std::path::PathBuf>) -> DirtyFlags {
        self.file_drop_with(paths, None, Modifiers::default())
    }

    pub fn file_drop_at(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Vec2,
        modifiers: Modifiers,
    ) -> DirtyFlags {
        self.file_drop_with(paths, Some(pos), modifiers)
    }

    pub fn file_drop_with(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Option<Vec2>,
        modifiers: Modifiers,
    ) -> DirtyFlags {
        self.external_drag_hover_active = false;
        if self.window_content_overlay.blocks_workspace_file_drop() {
            return DirtyFlags::NONE;
        }
        self.current_modifiers = modifiers;
        self.ctx.modifiers = modifiers;
        self.dispatch(AppEvent::FileDrop {
            paths,
            pos,
            modifiers,
        })
    }

    pub fn file_hover_cancelled(&mut self) -> DirtyFlags {
        self.external_drag_hover_active = false;
        if self.window_content_overlay.blocks_workspace_file_drop() {
            return DirtyFlags::NONE;
        }
        self.dispatch(AppEvent::FileHoverCancelled)
    }

    #[must_use]
    pub fn external_drag_probe_handle(&self) -> ExternalDragProbeHandle {
        self.external_drag_probe.handle()
    }

    pub fn set_external_drag_wake_handle(&mut self, wake: crate::splash::WakeHandle) {
        self.external_drag_probe.set_wake_handle(wake);
    }

    pub fn set_managed_external_drag_hud_enabled(&mut self, enabled: bool) {
        if self.managed_external_drag_hud_enabled != enabled {
            self.managed_external_drag_hud_enabled = enabled;
            self.mark(DirtyFlags::LAYOUT);
        }
    }

    #[must_use]
    pub fn poll_deferred_external_drop_validation(&self) -> Option<DeferredExternalDropValidation> {
        self.external_drag_probe.handle().try_take_completed_drop()
    }

    #[must_use]
    pub fn path_picker_drop_targets(&self) -> &[PathPickerDropTargetInfo] {
        &self.path_picker_drop_targets
    }

    #[must_use]
    pub fn hit_test_path_picker_drop_target(&self, pos: Vec2) -> Option<&PathPickerDropTargetInfo> {
        crate::path_picker_drop::hit_test_path_picker_targets(&self.path_picker_drop_targets, pos)
    }

    #[must_use]
    pub fn path_picker_drop_targets_handle(&self) -> PathPickerDropTargetsHandle {
        self.path_picker_drop_targets_handle.clone()
    }

    #[must_use]
    pub fn last_path_picker_drop_outcome(&self) -> Option<&PathPickerDropOutcome> {
        self.last_path_picker_drop_outcome.as_ref()
    }

    #[must_use]
    pub fn take_last_path_picker_drop_outcome(&mut self) -> Option<PathPickerDropOutcome> {
        self.last_path_picker_drop_outcome.take()
    }

    #[must_use]
    pub const fn last_inbound_drag_consumed_by_widget(&self) -> bool {
        self.last_inbound_drag_consumed_by_widget
    }

    #[must_use]
    pub const fn last_data_drag_consumed_by_widget(&self) -> bool {
        self.last_inbound_drag_consumed_by_widget
    }

    #[must_use]
    pub fn file_drop_state(&self, key: u64) -> Option<unbound_widgets::FileDropState> {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::FileDropState>(key)
            .cloned()
    }

    #[must_use]
    pub fn path_picker_drop_target_snapshot(&self) -> PathPickerDropTargetSnapshot {
        self.path_picker_drop_targets_handle
            .try_snapshot()
            .unwrap_or_else(|| PathPickerDropTargetSnapshot {
                targets: self.path_picker_drop_targets.clone(),
                hovered_target_root: None,
                hovered_drop_effect: None,
                hovered_rejection: None,
                consumed_by_widget: self.last_inbound_drag_consumed_by_widget,
            })
    }

    fn set_last_drag_consumed_by_widget(&mut self, consumed: bool) {
        self.last_inbound_drag_consumed_by_widget = consumed;
        self.ctx.last_drag_consumed_by_widget = consumed;
    }

    pub fn cancel_external_drag_session(&mut self) -> DirtyFlags {
        let had_active = self.external_drag_hover_active
            || self.managed_external_drag_hud.is_some()
            || self.pending_path_picker_drop.is_some()
            || self.last_inbound_drag_consumed_by_widget
            || self.global_drag_state.is_external_drag();
        self.external_drag_hover_active = false;
        self.managed_external_drag_hud = None;
        self.pending_path_picker_drop = None;
        self.set_last_drag_consumed_by_widget(false);
        self.external_drag_probe.cancel();
        self.path_picker_drop_targets_handle.clear_hover_state();
        if self.global_drag_state.is_external_drag() {
            let _ = self
                .drag_guard
                .cancel_with_arbitrator(&mut self.drag_arbitrator);
            self.clear_global_drag_state_if_active();
        }
        if had_active {
            self.force_rebuild = true;
            DirtyFlags::LAYOUT | DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    pub fn notify_inbound_drag_event_with_consumption(
        &mut self,
        event: unbound_platform::InboundDragEvent,
    ) -> (DirtyFlags, bool) {
        let flags = self.notify_inbound_drag_event(event);
        (flags, self.last_inbound_drag_consumed_by_widget)
    }

    fn apply_path_picker_drop(
        &mut self,
        grant: &DropCommitGrant,
        root_key: u64,
        input_key: u64,
        path: &std::path::Path,
    ) -> bool {
        if grant.target_id() != DropTargetId::new(root_key) {
            return false;
        }
        self.apply_path_picker_drop_inner(root_key, input_key, path);
        true
    }

    fn apply_path_picker_external_drop(
        &mut self,
        root_key: u64,
        input_key: u64,
        path: &std::path::Path,
    ) {
        self.apply_path_picker_drop_inner(root_key, input_key, path);
    }

    fn apply_path_picker_drop_inner(
        &mut self,
        root_key: u64,
        input_key: u64,
        path: &std::path::Path,
    ) {
        let raw = path.to_string_lossy();
        let final_path = unbound_widgets::normalize_path_input(&raw);
        self.ctx.set_text_input_value(input_key, final_path.clone());
        {
            let mut store = self.widget_state.borrow_mut();
            let runtime_state =
                store.entry::<crate::path_picker_dialog::PathPickerRuntimeState>(root_key);
            runtime_state.last_committed = Some(final_path.clone());
        }
        let _ = self.sync_form_binding(input_key);
        let _ = self.form_bindings.apply_commit(
            input_key,
            &mut *self.state as &mut dyn Any,
            &WidgetValue::Text(final_path.clone()),
        );
        self.last_path_picker_drop_outcome = Some(PathPickerDropOutcome::Accepted {
            root_key,
            path: final_path,
        });
    }

    fn poll_pending_path_picker_drop(&mut self) -> DirtyFlags {
        if self.pending_path_picker_drop.is_none() {
            return DirtyFlags::NONE;
        }
        let Some(completed) = self.external_drag_probe.handle().try_take_completed_drop() else {
            return DirtyFlags::NONE;
        };
        let pending = match self.pending_path_picker_drop.take() {
            Some(p) => p,
            None => return DirtyFlags::NONE,
        };
        if completed.generation_id != pending.generation_id {
            return DirtyFlags::NONE;
        }
        match crate::path_picker_drop::evaluate_path_picker_drop(
            pending.target.mode,
            &pending.target.accept_extensions,
            &pending.payload,
            Some(&completed.snapshot),
            false,
        ) {
            PathPickerDropEvaluation::Accept(path)
            | PathPickerDropEvaluation::OptimisticAccept(path) => {
                self.apply_path_picker_external_drop(
                    pending.target.root_key,
                    pending.target.input_key,
                    &path,
                );
                self.mark(DirtyFlags::ALL);
                DirtyFlags::ALL
            }
            PathPickerDropEvaluation::Reject(reason) => {
                let message = pending
                    .target
                    .labels
                    .format_drop_rejection(pending.target.mode, &reason);
                self.last_path_picker_drop_outcome = Some(PathPickerDropOutcome::Rejected {
                    root_key: pending.target.root_key,
                    reason,
                    message,
                });
                self.mark(DirtyFlags::PAINT);
                DirtyFlags::PAINT
            }
        }
    }

    #[must_use]
    pub const fn active_managed_external_drag_hud_carrier(&self) -> Option<DragHudCarrier> {
        self.active_managed_external_drag_hud_carrier
    }

    pub fn active_managed_external_drag_hud_spec(
        &mut self,
    ) -> Option<(unbound_widgets::DragFeedbackHudSpec, Option<Vec2>)> {
        if !self.managed_external_drag_hud_enabled || !self.drag_arbitrator.allows_file_drop_zone()
        {
            return None;
        }
        let managed = self.managed_external_drag_hud.as_ref()?.clone();
        let probe_snapshot = if !managed.elevated_mode && !managed.payload.files.is_empty() {
            self.external_drag_probe.handle().try_snapshot()
        } else {
            None
        };
        let hint = if managed.elevated_mode {
            unbound_widgets::ExternalDropHint::ElevatedGenericImport
        } else {
            build_external_drop_hint_from_payload(&managed.payload, probe_snapshot.as_ref())
        };
        let hud_ctx = ExternalDragHudContext {
            cursor: managed.cursor,
            payload: &managed.payload,
            hint: &hint,
            effect: managed.effect,
            elevated_mode: managed.elevated_mode,
            probe_snapshot: probe_snapshot.as_ref(),
        };
        let host_override = self.app.override_external_drag_hud(&self.state, &hud_ctx);
        if host_override.suppress_default_hud {
            return None;
        }
        let picker_reject = if host_override.reject_reason.is_none() {
            managed
                .cursor
                .and_then(|pos| self.hit_test_path_picker_drop_target(pos))
                .and_then(|target| {
                    let eval = crate::path_picker_drop::evaluate_path_picker_drop(
                        target.mode,
                        &target.accept_extensions,
                        &managed.payload,
                        probe_snapshot.as_ref(),
                        managed.elevated_mode,
                    );
                    eval.rejection()
                        .map(|reason| target.labels.format_drop_rejection(target.mode, reason))
                })
        } else {
            None
        };
        let effect = host_override.effect.unwrap_or_else(|| {
            if picker_reject.is_some() {
                unbound_workspace::DropEffect::None
            } else {
                managed.effect
            }
        });
        let reject_reason = host_override
            .reject_reason
            .or(picker_reject)
            .or(managed.virtual_files_rejected_reason);
        let spec = unbound_widgets::DragFeedbackHudSpec::InboundExternalDrag {
            hint,
            effect,
            target_label: host_override.target_label,
            reject_reason,
        }
        .with_labels(crate::i18n::drag_hud_labels(self.ctx.locale()));
        Some((spec, managed.cursor))
    }

    pub fn notify_inbound_drag_event(
        &mut self,
        event: unbound_platform::InboundDragEvent,
    ) -> DirtyFlags {
        let dropped = event.is_drop();
        let hovering = matches!(event.phase, unbound_platform::InboundDragPhase::Hover);
        if self.window_content_overlay.blocks_workspace_file_drop()
            || !self.drag_arbitrator.allows_file_drop_zone()
        {
            if !hovering || !self.drag_arbitrator.allows_file_drop_zone() {
                self.external_drag_hover_active = false;
                self.managed_external_drag_hud = None;
                self.external_drag_probe.cancel();
                self.set_last_drag_consumed_by_widget(false);
                self.path_picker_drop_targets_handle.clear_hover_state();
            }
            return DirtyFlags::NONE;
        }
        let mods = Modifiers {
            shift: event.modifiers.shift,
            ctrl: event.modifiers.control,
            alt: event.modifiers.alt,
            meta: event.modifiers.meta,
        };
        let cursor_pos = event.pos.map(|(x, y)| Vec2::new(x, y));
        let mut hud_dirty = DirtyFlags::NONE;
        let has_path_pickers =
            !self.registered_path_pickers.is_empty() || !self.path_picker_drop_targets.is_empty();
        match event.phase {
            unbound_platform::InboundDragPhase::Hover => {
                self.pending_path_picker_drop = None;
                let probe_snap = if !event.payload.files.is_empty() {
                    Some(self.external_drag_probe.begin_hover(&event.payload.files))
                } else {
                    self.external_drag_probe.cancel();
                    None
                };
                let hit_picker =
                    cursor_pos.and_then(|pos| self.hit_test_path_picker_drop_target(pos).cloned());
                let hovered_root = hit_picker.as_ref().map(|target| target.root_key);
                if let Some(target) = hit_picker {
                    let eval = crate::path_picker_drop::evaluate_path_picker_drop(
                        target.mode,
                        &target.accept_extensions,
                        &event.payload,
                        probe_snap.as_ref(),
                        false,
                    );
                    self.set_last_drag_consumed_by_widget(true);
                    self.path_picker_drop_targets_handle.update_hover_state(
                        Some(target.root_key),
                        Some(eval.drop_effect()),
                        eval.rejection().cloned(),
                        true,
                    );
                } else {
                    self.set_last_drag_consumed_by_widget(false);
                    self.path_picker_drop_targets_handle
                        .update_hover_state(None, None, None, false);
                }
                let mapped_effect = match event.negotiated_effect {
                    unbound_platform::DropEffect::None => unbound_workspace::DropEffect::None,
                    unbound_platform::DropEffect::Copy => unbound_workspace::DropEffect::Copy,
                    unbound_platform::DropEffect::Move => unbound_workspace::DropEffect::Move,
                    unbound_platform::DropEffect::Link => unbound_workspace::DropEffect::Link,
                };
                self.managed_external_drag_hud =
                    Some(external_drag_probe::ManagedExternalDragHudState {
                        payload: event.payload.clone(),
                        cursor: cursor_pos,
                        effect: mapped_effect,
                        elevated_mode: false,
                        virtual_files_rejected_reason: event.virtual_files_rejected_reason.clone(),
                    });
                let summary = Self::build_external_drag_payload_summary(
                    &event.payload,
                    probe_snap.as_ref(),
                    false,
                );
                if self.update_external_global_drag_state(
                    summary,
                    cursor_pos,
                    mapped_effect,
                    hovered_root,
                ) {
                    hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                if self.managed_external_drag_hud_enabled || has_path_pickers {
                    hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT);
                }
            }
            unbound_platform::InboundDragPhase::Drop => {
                let hit_picker =
                    cursor_pos.and_then(|pos| self.hit_test_path_picker_drop_target(pos).cloned());
                if self.global_drag_state.is_external_drag() {
                    let _ = self
                        .drag_guard
                        .cancel_with_arbitrator(&mut self.drag_arbitrator);
                    if self.clear_global_drag_state_if_active() {
                        hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    }
                }
                if self.managed_external_drag_hud.take().is_some() || has_path_pickers {
                    hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT);
                }
                if let Some(target) = hit_picker {
                    self.external_drag_hover_active = false;
                    self.set_last_drag_consumed_by_widget(true);
                    self.path_picker_drop_targets_handle
                        .update_hover_state(None, None, None, true);
                    self.current_modifiers = mods;
                    self.ctx.modifiers = mods;
                    if event.payload.files.len() == 1 {
                        if let Some(done_snap) =
                            self.external_drag_probe.on_drop(&event.payload.files)
                        {
                            match crate::path_picker_drop::evaluate_path_picker_drop(
                                target.mode,
                                &target.accept_extensions,
                                &event.payload,
                                Some(&done_snap),
                                false,
                            ) {
                                PathPickerDropEvaluation::Accept(path)
                                | PathPickerDropEvaluation::OptimisticAccept(path) => {
                                    self.apply_path_picker_external_drop(
                                        target.root_key,
                                        target.input_key,
                                        &path,
                                    );
                                }
                                PathPickerDropEvaluation::Reject(reason) => {
                                    let message =
                                        target.labels.format_drop_rejection(target.mode, &reason);
                                    self.last_path_picker_drop_outcome =
                                        Some(PathPickerDropOutcome::Rejected {
                                            root_key: target.root_key,
                                            reason,
                                            message,
                                        });
                                }
                            }
                        } else {
                            let generation_id =
                                self.external_drag_probe.handle().active_generation();
                            self.pending_path_picker_drop =
                                Some(crate::path_picker_drop::PendingPathPickerDrop {
                                    target,
                                    generation_id,
                                    payload: event.payload.clone(),
                                });
                        }
                    } else {
                        self.external_drag_probe.cancel();
                        let eval = crate::path_picker_drop::evaluate_path_picker_drop(
                            target.mode,
                            &target.accept_extensions,
                            &event.payload,
                            None,
                            false,
                        );
                        if let Some(reason) = eval.rejection().cloned() {
                            let message = target.labels.format_drop_rejection(target.mode, &reason);
                            self.last_path_picker_drop_outcome =
                                Some(PathPickerDropOutcome::Rejected {
                                    root_key: target.root_key,
                                    reason,
                                    message,
                                });
                        }
                    }
                    let flags = DirtyFlags::ALL | hud_dirty;
                    self.mark(flags);
                    return flags;
                }
                self.set_last_drag_consumed_by_widget(false);
                self.path_picker_drop_targets_handle.clear_hover_state();
                if !event.payload.files.is_empty() {
                    let _ = self.external_drag_probe.on_drop(&event.payload.files);
                }
            }
            unbound_platform::InboundDragPhase::Leave => {
                let cancel_flags = self.cancel_external_drag_session();
                if cancel_flags != DirtyFlags::NONE || has_path_pickers {
                    hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
            }
        }
        self.external_drag_hover_active = hovering;
        self.current_modifiers = mods;
        self.ctx.modifiers = mods;
        let flags = self.dispatch(AppEvent::InboundDragPayload {
            payload: event.payload,
            dropped,
            phase: event.phase,
            pos: cursor_pos,
            modifiers: mods,
            allowed_effects: event.allowed_effects,
            preferred_effect: event.preferred_effect,
            is_right_drag: event.is_right_drag,
            negotiated_effect: event.negotiated_effect,
            virtual_file_drop: event.virtual_file_drop,
            virtual_files_rejected_reason: event.virtual_files_rejected_reason,
        }) | hud_dirty;
        self.mark(flags);
        flags
    }

    pub fn notify_inbound_drag_payload(
        &mut self,
        payload: unbound_platform::PlatformDragPayload,
        dropped: bool,
    ) -> DirtyFlags {
        self.notify_inbound_drag_event(unbound_platform::InboundDragEvent {
            phase: if dropped {
                unbound_platform::InboundDragPhase::Drop
            } else {
                unbound_platform::InboundDragPhase::Hover
            },
            payload,
            ..unbound_platform::InboundDragEvent::default()
        })
    }

    pub fn notify_elevated_drag_hover(
        &mut self,
        hovering: bool,
        pos: Option<Vec2>,
        cursor_screen: (i32, i32),
    ) -> DirtyFlags {
        if self.window_content_overlay.blocks_workspace_file_drop()
            || !self.drag_arbitrator.allows_file_drop_zone()
        {
            if !hovering || !self.drag_arbitrator.allows_file_drop_zone() {
                self.external_drag_hover_active = false;
                self.managed_external_drag_hud = None;
            }
            return DirtyFlags::NONE;
        }
        let mut hud_dirty = DirtyFlags::NONE;
        if hovering {
            let hovered_root = pos
                .and_then(|p| self.hit_test_path_picker_drop_target(p))
                .map(|t| t.root_key);
            self.managed_external_drag_hud =
                Some(external_drag_probe::ManagedExternalDragHudState {
                    payload: unbound_platform::PlatformDragPayload::default(),
                    cursor: pos,
                    effect: unbound_workspace::DropEffect::Copy,
                    elevated_mode: true,
                    virtual_files_rejected_reason: None,
                });
            let summary = DragPayloadSummary::new().with_elevated_mode(true);
            if self.update_external_global_drag_state(
                summary,
                pos,
                unbound_workspace::DropEffect::Copy,
                hovered_root,
            ) {
                hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
            if self.managed_external_drag_hud_enabled
                || !self.registered_path_pickers.is_empty()
                || !self.path_picker_drop_targets.is_empty()
            {
                hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT);
            }
        } else {
            if self.global_drag_state.is_external_drag() {
                let _ = self
                    .drag_guard
                    .cancel_with_arbitrator(&mut self.drag_arbitrator);
                if self.clear_global_drag_state_if_active() {
                    hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
            }
            if self.managed_external_drag_hud.take().is_some()
                || !self.registered_path_pickers.is_empty()
                || !self.path_picker_drop_targets.is_empty()
            {
                hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT);
            }
        }
        self.external_drag_hover_active = hovering;
        let flags = self.dispatch(AppEvent::ElevatedDragHover {
            hovering,
            pos,
            cursor_screen,
        }) | hud_dirty;
        self.mark(flags);
        flags
    }

    pub fn set_clipboard(&mut self, provider: Box<dyn ClipboardProvider>) {
        self.ctx.set_clipboard(provider);
    }

    pub fn sync_physical_viewport(&mut self, physical_size: Vec2, os_scale: f32) -> DirtyFlags {
        let phys = Vec2::new(physical_size.x.max(1.0), physical_size.y.max(1.0));
        let valid_os = if os_scale.is_finite() && os_scale > 0.0 {
            os_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        let prev_full = self.full_viewport;
        let prev_scale = self.ctx.effective_scale();
        self.ctx.physical_viewport = phys;
        self.ctx.os_scale = valid_os;
        let next_full = self.ctx.sync_viewport_from_physical();
        self.full_viewport = next_full;
        let content_vp = self.devtools_content_viewport();
        self.last_devtools_content_viewport = content_vp;
        self.ctx.viewport = content_vp.size;
        let next_scale = self.ctx.effective_scale();
        if (next_full - prev_full).length() > 0.01 || (next_scale - prev_scale).abs() > 1e-4 {
            self.last_effective_scale = next_scale;
            if self.exploded_view.is_active() {
                self.sync_exploded_router_resolver();
            }
            if self.frame_count > 0 {
                self.begin_viewport_resize();
            }
            self.force_rebuild = true;
            let flags = self
                .dispatch(AppEvent::Resize {
                    size: content_vp.size,
                })
                .merge(DirtyFlags::ALL);
            self.mark(flags);
            flags
        } else {
            DirtyFlags::NONE
        }
    }

    pub fn set_locale(&mut self, locale: impl Into<String>) -> DirtyFlags {
        let tag = locale.into();
        self.ctx.set_locale(tag.clone());
        self.inspector.devtools_mut().locale = unbound_i18n::Locale::from_tag(&tag);
        self.force_rebuild = true;
        let flags = self
            .dispatch(AppEvent::LocaleChanged { locale: tag })
            .merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::TEXT);
        self.mark(flags);
        flags
    }

    pub fn notify_locale_format_changed(&mut self) -> DirtyFlags {
        if self.ctx.refresh_system_date_time_format() {
            let flags = DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::TEXT;
            self.mark(flags);
            flags
        } else {
            DirtyFlags::NONE
        }
    }

    #[must_use]
    pub const fn follows_system_theme(&self) -> bool {
        self.ctx.follow_system_theme
    }

    #[must_use]
    pub fn active_palette(&self) -> unbound_theme::Palette {
        unbound_theme::ThemeSet::for_product_with_system_accent(
            self.ctx.preset,
            self.ctx.accent,
            self.ctx.resolved_system_accent(),
        )
        .palette(self.ctx.theme)
        .with_transparent_mica_calibration(self.ctx.backdrop_active)
    }

    pub fn set_theme(&mut self, kind: ThemeKind) -> DirtyFlags {
        let prev = self.ctx.theme;
        self.ctx.theme = kind;
        self.tray_host.borrow().sync_theme(kind);
        let base_dirty = if (prev == ThemeKind::HighContrast) != (kind == ThemeKind::HighContrast) {
            DirtyFlags::THEME_LUT | DirtyFlags::CHROME_PAINT
        } else {
            DirtyFlags::THEME_LUT
        };
        let flags = self.dispatch(AppEvent::Theme { kind }).merge(base_dirty);
        self.mark(flags);
        flags
    }

    pub fn sync_theme_driver_palette_at(
        &self,
        driver: &mut crate::theme_driver::ThemeTransitionDriver,
        now_secs: f64,
        force_instant: bool,
    ) -> crate::theme_driver::ThemeSyncOutcome {
        let sync_id = if self.ctx.custom_palettes().is_some() {
            crate::theme_driver::make_custom_palette_sync_id(
                self.ctx.custom_palette_revision(),
                self.ctx.theme,
            )
        } else {
            let key = crate::theme_driver::make_theme_snapshot_key(
                self.ctx.theme,
                self.ctx.preset,
                self.ctx.accent,
                self.ctx.resolved_system_accent(),
            );
            let mut hasher = rustc_hash::FxHasher::default();
            core::hash::Hash::hash(&key, &mut hasher);
            core::hash::Hasher::finish(&hasher) & ((1u64 << 63) - 1)
        };
        let palette = self.ctx.active_palette();
        driver.sync_palette_at(
            sync_id,
            &palette,
            self.ctx.theme_transition,
            now_secs,
            self.motion_policy(),
            force_instant,
        )
    }

    #[must_use]
    pub fn text_render_report(&self) -> unbound_text::TextRenderReport {
        self.glyph_cache.report()
    }

    #[must_use]
    pub fn text_settings(&self) -> &unbound_text::TextRenderSettings {
        self.glyph_cache.settings()
    }

    pub fn apply_text_settings(
        &mut self,
        settings: &unbound_text::TextRenderSettings,
    ) -> unbound_text::InvalidationTier {
        let tier = self
            .glyph_cache
            .apply_settings(settings, Some(&mut self.text_engine));
        if tier != unbound_text::InvalidationTier::None {
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::ALL;
        }
        tier
    }

    pub fn a11y(&mut self, target: u64, action: A11yAction, value: Option<String>) -> DirtyFlags {
        let top_modal = self.overlays.top_modal_node();
        let target_in_modal =
            top_modal.is_none_or(|modal_key| self.is_node_descendant_of_overlay(target, modal_key));
        if !crate::input_arbiter::InputArbiter::allows_a11y_target(top_modal, target_in_modal) {
            return DirtyFlags::NONE;
        }
        let target_disabled = self
            .collector
            .semantics
            .get(target)
            .is_some_and(|node| node.disabled);
        let mut focus_dirty = DirtyFlags::NONE;
        match action {
            A11yAction::Focus => {
                if !target_disabled {
                    let fid = FocusId::new(target);
                    let changed = if self.collector.focus_tree().is_focusable(fid) {
                        self.focus
                            .request_focus_in_tree(
                                self.collector.focus_tree(),
                                fid,
                                FocusCause::Programmatic,
                            )
                            .is_some()
                    } else {
                        self.focus.request_focus(fid, FocusCause::Programmatic);
                        self.pending_focus_request = Some((target, FocusCause::Programmatic));
                        true
                    };
                    if changed {
                        self.sync_focus_context();
                        self.request_bring_into_view(target);
                        focus_dirty = focus_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    }
                }
                return self
                    .dispatch(AppEvent::A11y {
                        target,
                        action,
                        value,
                    })
                    .merge(focus_dirty);
            }
            A11yAction::Blur => {
                if let Some(fc) = self.focus.blur() {
                    self.sync_focus_context();
                    focus_dirty = DirtyFlags::PAINT.merge(self.emit_focus_changed(fc));
                }
                return self
                    .dispatch(AppEvent::A11y {
                        target,
                        action,
                        value,
                    })
                    .merge(focus_dirty);
            }
            A11yAction::ScrollIntoView => {
                self.request_bring_into_view(target);
                focus_dirty = focus_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
            A11yAction::Click => {
                if !target_disabled {
                    if let Some(dirty) = self.handle_a11y_click(target) {
                        return dirty;
                    }
                    let click_dirty = self.synthesize_keyboard_click(target);
                    if click_dirty != DirtyFlags::NONE {
                        return focus_dirty.merge(click_dirty);
                    }
                }
            }
            A11yAction::SetValue => {
                if !target_disabled
                    && let Some(ref val) = value
                    && let Some(dirty) = self.handle_a11y_set_value(target, val)
                {
                    return dirty;
                }
            }
            A11yAction::Increment => {
                if !target_disabled && let Some(dirty) = self.handle_a11y_step(target, 1) {
                    return dirty;
                }
            }
            A11yAction::Decrement => {
                if !target_disabled && let Some(dirty) = self.handle_a11y_step(target, -1) {
                    return dirty;
                }
            }
            A11yAction::Expand => {
                if !target_disabled
                    && let Some(dirty) = self.handle_a11y_expand_collapse(target, true)
                {
                    return dirty;
                }
            }
            A11yAction::Collapse => {
                if !target_disabled
                    && let Some(dirty) = self.handle_a11y_expand_collapse(target, false)
                {
                    return dirty;
                }
            }
            _ => {}
        }
        self.dispatch(AppEvent::A11y {
            target,
            action,
            value,
        })
        .merge(focus_dirty)
    }

    fn node_center_logical(&self, key: u64) -> Vec2 {
        if let Some(&node_id) = self.node_keys.get(&key)
            && let Some(node) = self.world.get(node_id)
        {
            let r = node.world_rect;
            return Vec2::new(r.origin.x + r.size.x * 0.5, r.origin.y + r.size.y * 0.5);
        }
        if let Some(sem) = self.collector.semantics.get(key) {
            let r = sem.bounds;
            return Vec2::new(r.origin.x + r.size.x * 0.5, r.origin.y + r.size.y * 0.5);
        }
        Vec2::ZERO
    }

    fn handle_a11y_set_value(&mut self, target: u64, value: &str) -> Option<DirtyFlags> {
        let owner_key = self.resolve_mounted_widget_key(target).unwrap_or(target);
        let (_, widget) = self.mounted_widgets.get(&owner_key).cloned()?;
        let any = widget.as_any();

        if any.is::<unbound_widgets::TextInputDesc>() || any.is::<unbound_widgets::TextAreaDesc>() {
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, unbound_widgets::TextEditState::new);
                st.set_text(value);
            }
            let _ = self.sync_form_binding(owner_key);
            let _ = self.commit_text_input(owner_key, true);
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if any.is::<unbound_widgets::PasswordBoxDesc>() {
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, unbound_widgets::PasswordBoxState::new);
                st.text = value.to_owned();
            }
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if any.is::<unbound_widgets::SearchBoxDesc>() {
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, unbound_widgets::SearchBoxState::new);
                st.edit.set_text(value);
            }
            let _ = self.sync_form_binding(owner_key);
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if let Some(desc) = any.downcast_ref::<unbound_widgets::SliderDesc>() {
            let parsed = value.trim().parse::<f32>().ok()?;
            if !parsed.is_finite() {
                return None;
            }
            let lo = desc.min.min(desc.max);
            let hi = desc.min.max(desc.max);
            let clamped = parsed.clamp(lo, hi);
            self.widget_state
                .borrow_mut()
                .insert_state(owner_key, clamped);
            let _ = self.sync_form_binding(owner_key);
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if let Some(desc) = any.downcast_ref::<unbound_widgets::NumberInputDesc>() {
            let parsed = value.trim().parse::<f64>().ok()?;
            if !parsed.is_finite() {
                return None;
            }
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, || {
                    unbound_widgets::NumberInputState::new(desc.min.max(0.0).min(desc.max))
                });
                let _ = st.set_value(parsed, desc);
            }
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if let Some(desc) = any.downcast_ref::<unbound_widgets::SelectDesc>() {
            let trimmed = value.trim();
            let resolved_idx = trimmed
                .parse::<usize>()
                .ok()
                .filter(|&idx| idx < desc.options.len())
                .or_else(|| {
                    desc.options
                        .iter()
                        .position(|opt| opt == trimmed || opt.eq_ignore_ascii_case(trimmed))
                })?;
            if desc.option_disabled(resolved_idx) {
                return None;
            }
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, || unbound_widgets::SelectState {
                    open: false,
                    selected: desc.initial_selection,
                    highlighted: desc.initial_selection,
                });
                st.selected = Some(resolved_idx);
                st.highlighted = Some(resolved_idx);
                st.close();
            }
            let _ = self.sync_form_binding(owner_key);
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        None
    }

    fn handle_a11y_step(&mut self, target: u64, direction: i32) -> Option<DirtyFlags> {
        let owner_key = self.resolve_mounted_widget_key(target).unwrap_or(target);
        let (_, widget) = self.mounted_widgets.get(&owner_key).cloned()?;
        let any = widget.as_any();

        if let Some(desc) = any.downcast_ref::<unbound_widgets::SliderDesc>() {
            let lo = desc.min.min(desc.max);
            let hi = desc.min.max(desc.max);
            let step = if desc.step.is_finite() && desc.step > 0.0 {
                desc.step
            } else {
                ((hi - lo) * 0.05).max(0.01)
            };
            let next = {
                let mut store = self.widget_state.borrow_mut();
                let cur = *store.use_state_or_init(owner_key, || desc.value);
                let updated = (cur + step * direction as f32).clamp(lo, hi);
                store.insert_state(owner_key, updated);
                updated
            };
            let _ = next;
            let _ = self.sync_form_binding(owner_key);
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if let Some(desc) = any.downcast_ref::<unbound_widgets::NumberInputDesc>() {
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, || {
                    unbound_widgets::NumberInputState::new(desc.min.max(0.0).min(desc.max))
                });
                let _ = st.step_by(direction, desc);
            }
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if let Some(desc) = any.downcast_ref::<unbound_widgets::SelectDesc>() {
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, || unbound_widgets::SelectState {
                    open: false,
                    selected: desc.initial_selection,
                    highlighted: desc.initial_selection,
                });
                st.step(desc, direction > 0);
            }
            let _ = self.sync_form_binding(owner_key);
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        None
    }

    fn handle_a11y_expand_collapse(&mut self, target: u64, expand: bool) -> Option<DirtyFlags> {
        let owner_key = self.resolve_mounted_widget_key(target).unwrap_or(target);
        if let Some((_, widget)) = self.mounted_widgets.get(&owner_key).cloned()
            && let Some(desc) = widget
                .as_any()
                .downcast_ref::<unbound_widgets::SelectDesc>()
        {
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, || unbound_widgets::SelectState {
                    open: false,
                    selected: desc.initial_selection,
                    highlighted: desc.initial_selection,
                });
                if expand {
                    st.open();
                } else {
                    st.close();
                }
            }
            if !expand {
                let popup_key = select_popup_key(owner_key);
                self.dismissed_select_popups.insert(popup_key);
                self.overlays.unregister_layer_overlay(popup_key);
                self.active_select_popups
                    .retain(|p| p.select_key != owner_key);
                self.sync_overlay_context();
            }
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if self.active_settings_expanders.borrow().contains(&target) {
            let currently_expanded = self
                .widget_state
                .borrow()
                .get::<crate::settings::SettingsExpanderAnimState>(target)
                .map(|st| st.target_expanded);
            if currently_expanded == Some(expand) {
                return Some(DirtyFlags::NONE);
            }
            let pos = self.node_center_logical(target);
            let dirty = self.dispatch(AppEvent::Click {
                node: target,
                pos,
                count: 1,
            });
            return Some(dirty.merge(DirtyFlags::PAINT));
        }
        None
    }

    pub fn sync_wall_clock(&mut self, dt_secs: f64) {
        if dt_secs.is_finite() && dt_secs > 0.0 {
            self.time += dt_secs;
            self.ctx.time = self.time;
            self.pending_wall_clock_advance += dt_secs;
        }
    }

    pub fn advance(&mut self, dt: f32) {
        let _ = self.advance_with_clock(dt, dt);
    }

    fn advance_with_clock(&mut self, anim_dt: f32, clock_dt: f32) -> DirtyFlags {
        let mut content_anim_dirty = DirtyFlags::NONE;
        let step = anim_dt.max(0.0);
        let pre_advanced = core::mem::take(&mut self.pending_wall_clock_advance);
        let target_clock_step = f64::from(clock_dt.max(step));
        let remaining_clock_step = (target_clock_step - pre_advanced).max(0.0);
        self.time += remaining_clock_step;
        self.ctx.time = self.time;
        if step > 0.0 {
            self.last_tick_keep_animating = false;
            self.pending_avoidance_dt_sec = (self.pending_avoidance_dt_sec + step).min(0.25);
            if self
                .ctx
                .motion_policy
                .effective_enabled(unbound_anim::MotionCategory::Decorative)
            {
                let eff_dt = self
                    .ctx
                    .motion_policy
                    .effective_dt_for(unbound_anim::MotionCategory::Decorative, step);
                if eff_dt > 0.0 {
                    self.shimmer_phase =
                        (self.shimmer_phase + eff_dt / SKELETON_PERIOD).rem_euclid(1.0);
                    self.spinner_phase = (self.spinner_phase
                        + eff_dt * unbound_widgets::spinner::SPINNER_ROTATIONS_PER_SEC)
                        .rem_euclid(1.0);
                }
            }
        }
        if let Some(deadline_ms) = self.resize_settle_deadline_ms
            && self.now_ms() >= deadline_ms
        {
            self.resize_settle_deadline_ms = None;
            if self.avoidance_session.is_resizing() {
                self.avoidance_session.set_resizing(false);
                self.force_rebuild = true;
                self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
        }
        if step > 0.0 && self.has_active_avoidance_animations {
            self.force_rebuild = true;
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        if self.ctx.tick_scale_osd(step) {
            self.force_rebuild = true;
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        if let Some(session) = self.auto_scroll {
            let found = self
                .scroll_areas
                .iter()
                .rev()
                .find(|area| area.id == session.scroll_key)
                .cloned();
            let mut keep_active = false;
            if let Some(area) = found {
                self.scroll_persistence.cancel_on_user_interrupt(area.id);
                let desc = area.to_scroll_view_desc();
                let axes = unbound_widgets::AutoScrollAxes::from_desc(&desc);
                if area.auto_scroll && axes.any() && !self.auto_scroll_disabled.contains(&area.id) {
                    keep_active = true;
                    if let Some(active) = self.auto_scroll.as_mut() {
                        active.axes = axes;
                    }
                    let (vel, dir) = unbound_widgets::compute_auto_scroll_velocity(
                        session.pointer - session.anchor,
                        axes,
                    );
                    if let Some(active) = self.auto_scroll.as_mut() {
                        active.direction = dir;
                    }
                    self.ctx.cursor = auto_scroll_cursor::auto_scroll_cursor_kind(axes, dir);
                    let auto_scroll_dt = clamp_auto_scroll_dt(anim_dt);
                    if vel.length_squared() > 0.0 && auto_scroll_dt > 0.0 {
                        let moved_offset = {
                            let mut store = self.widget_state.borrow_mut();
                            let st = store.use_state_or_init::<unbound_widgets::ScrollState>(
                                area.id,
                                unbound_widgets::ScrollState::new,
                            );
                            st.scroll_by_immediate(&desc, vel * auto_scroll_dt)
                                .then(|| st.offset())
                        };
                        if let Some(after) = moved_offset {
                            self.force_rebuild = true;
                            let app_dirty = self.dispatch(AppEvent::ScrollChanged {
                                target: area.id,
                                offset: after,
                            });
                            self.mark((DirtyFlags::LAYOUT | DirtyFlags::PAINT).merge(app_dirty));
                        }
                    }
                }
            }
            if !keep_active {
                self.exit_auto_scroll();
            }
        }
        if let Some(lease) = self.edge_autoscroll {
            if step > 0.0 && lease.axes.any() {
                if let Some(area) = self
                    .scroll_areas
                    .iter()
                    .rev()
                    .find(|a| a.id == lease.scroll_area_id)
                    .cloned()
                {
                    let desc = area.to_scroll_view_desc();
                    let area_axes = unbound_widgets::EdgeScrollAxes::from_desc(&desc);
                    let effective_axes = unbound_widgets::EdgeScrollAxes {
                        horizontal: lease.axes.horizontal && area_axes.horizontal,
                        vertical: lease.axes.vertical && area_axes.vertical,
                    };
                    if effective_axes.any() {
                        let delta = unbound_widgets::compute_edge_autoscroll_2d(
                            lease.viewport,
                            lease.pointer_viewport,
                            effective_axes,
                            &lease.config,
                            step,
                        );
                        if delta.length_squared() > 0.0 {
                            let moved_offset = {
                                let mut store = self.widget_state.borrow_mut();
                                let st = store.use_state_or_init::<unbound_widgets::ScrollState>(
                                    area.id,
                                    unbound_widgets::ScrollState::new,
                                );
                                st.scroll_by_immediate(&desc, delta).then(|| st.offset())
                            };
                            if let Some(after) = moved_offset {
                                self.force_rebuild = true;
                                let app_dirty = self.dispatch(AppEvent::ScrollChanged {
                                    target: area.id,
                                    offset: after,
                                });
                                self.mark(
                                    (DirtyFlags::LAYOUT | DirtyFlags::PAINT).merge(app_dirty),
                                );
                            }
                        }
                    }
                }
            }
        }
        if step > 0.0 && !self.scroll_areas.is_empty() {
            let policy = self.ctx.motion_policy;
            let (anim_moved, scrollbar_changed) = {
                let mut store = self.widget_state.borrow_mut();
                let mut anim_moved = false;
                let mut changed = false;
                for area in &self.scroll_areas {
                    if let Some(st) = store.get_mut::<unbound_widgets::ScrollState>(area.id) {
                        let desc = area.to_scroll_view_desc();
                        if st.is_animating() && st.step_with_policy(&desc, step, policy) {
                            anim_moved = true;
                        }
                        let v_thumb = unbound_widgets::scrollbar_thumb_node(
                            area.id,
                            unbound_widgets::ScrollbarAxis::Vertical,
                        );
                        let v_track = unbound_widgets::scrollbar_track_node(
                            area.id,
                            unbound_widgets::ScrollbarAxis::Vertical,
                        );
                        let h_thumb = unbound_widgets::scrollbar_thumb_node(
                            area.id,
                            unbound_widgets::ScrollbarAxis::Horizontal,
                        );
                        let h_track = unbound_widgets::scrollbar_track_node(
                            area.id,
                            unbound_widgets::ScrollbarAxis::Horizontal,
                        );
                        let hovering = area.viewport.contains_point(self.ctx.pointer)
                            && (self.ctx.hovered == Some(area.id)
                                || self.ctx.hovered == Some(v_thumb)
                                || self.ctx.hovered == Some(v_track)
                                || self.ctx.hovered == Some(h_thumb)
                                || self.ctx.hovered == Some(h_track));
                        if st.tick_scrollbar_with_policy(step, hovering, policy) {
                            changed = true;
                        }
                    }
                }
                (anim_moved, changed)
            };
            if anim_moved {
                self.force_rebuild = true;
                self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            } else if scrollbar_changed {
                self.mark(DirtyFlags::PAINT);
            }
            if anim_moved || scrollbar_changed {
                self.last_tick_keep_animating = true;
            }
        }
        if step > 0.0 && !self.active_settings_expanders.borrow().is_empty() {
            let policy = self.ctx.motion_policy;
            let keys: Vec<u64> = self.active_settings_expanders.borrow().clone();
            let mut expander_changed = false;
            {
                let mut store = self.widget_state.borrow_mut();
                for key in keys {
                    if let Some(anim) =
                        store.get_mut::<crate::settings::SettingsExpanderAnimState>(key)
                    {
                        if anim.step(step, policy) {
                            expander_changed = true;
                        }
                    }
                }
            }
            if expander_changed {
                self.last_tick_keep_animating = true;
                self.force_rebuild = true;
                self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
        }
        if step > 0.0 && !self.active_tick_widgets.is_empty() {
            let policy = self.ctx.motion_policy;
            let mut any_repaint = false;
            let mut any_relayout = false;
            let mut all_repainted_are_tier2 = true;
            let mut next_active = Vec::with_capacity(self.active_tick_widgets.len());
            {
                let mut store = self.widget_state.borrow_mut();
                for &key in &self.active_tick_widgets {
                    if let Some((_, widget)) = self.mounted_widgets.get(&key) {
                        let outcome = widget.tick_erased(key, step, policy, &mut store);
                        if outcome.repaint
                            && !self.retained_anim_slots.iter().any(|slot| slot.key == key)
                        {
                            all_repainted_are_tier2 = false;
                        }
                        any_repaint |= outcome.repaint;
                        any_relayout |= outcome.relayout;
                        if outcome.keep_animating {
                            next_active.push(key);
                        }
                    }
                }
            }
            self.active_tick_widgets = next_active;
            if !self.active_tick_widgets.is_empty() {
                self.last_tick_keep_animating = true;
            }
            if any_relayout {
                let flags = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                self.force_rebuild = true;
                self.mark(flags);
                content_anim_dirty = content_anim_dirty.merge(flags);
            } else if any_repaint {
                let can_keep_tier2 = all_repainted_are_tier2
                    && !self.force_rebuild
                    && !self.retained_anim_slots.is_empty()
                    && (self.dirty == DirtyFlags::NONE
                        || (self.dirty == DirtyFlags::PAINT && self.only_builtin_anim_dirty));
                if can_keep_tier2 {
                    self.dirty = DirtyFlags::PAINT;
                    self.only_builtin_anim_dirty = true;
                } else {
                    self.mark(DirtyFlags::PAINT);
                }
                content_anim_dirty = content_anim_dirty.merge(DirtyFlags::PAINT);
            }
        }
        if step > 0.0 && self.animation_demand.borrow().has_continuous() {
            self.mark(DirtyFlags::PAINT);
        }
        if step > 0.0 {
            let policy = self.ctx.motion_policy;
            let (
                content_hosts,
                loading_scopes,
                tabs_keys,
                nav_views,
                collapsible_panes,
                drawers,
                panel_stacks,
                presence_motions,
                dynamic_split_panes,
            ) = {
                let anims = self.active_content_animations.borrow();
                (
                    anims.content_hosts.clone(),
                    anims.loading_scopes.clone(),
                    anims.tabs.clone(),
                    anims.nav_views.clone(),
                    anims.collapsible_panes.clone(),
                    anims.drawers.clone(),
                    anims.panel_stacks.clone(),
                    anims.presence_motions.clone(),
                    anims.dynamic_split_panes.clone(),
                )
            };
            let mut paint_changed = false;
            let mut zero_layout_paint_changed = false;
            let mut layout_changed = false;
            let mut still_continuous = false;
            let mut next_discrete_wake_ms: Option<u32> = None;
            let mut next_content_hosts = Vec::with_capacity(content_hosts.len());
            let mut next_loading_scopes = Vec::with_capacity(loading_scopes.len());
            let mut next_tabs = Vec::with_capacity(tabs_keys.len());
            let mut next_nav_views = Vec::with_capacity(nav_views.len());
            let mut next_collapsible_panes = Vec::with_capacity(collapsible_panes.len());
            let mut next_drawers = Vec::with_capacity(drawers.len());
            let mut next_panel_stacks = Vec::with_capacity(panel_stacks.len());
            let mut next_presence_motions = Vec::with_capacity(presence_motions.len());
            let mut next_dynamic_split_panes = Vec::with_capacity(dynamic_split_panes.len());
            let mut pane_settled_callbacks: Vec<(bool, CollapsiblePaneSettledCallback)> =
                Vec::new();
            if !content_hosts.is_empty()
                || !loading_scopes.is_empty()
                || !tabs_keys.is_empty()
                || !nav_views.is_empty()
                || !collapsible_panes.is_empty()
                || !drawers.is_empty()
                || !panel_stacks.is_empty()
                || !presence_motions.is_empty()
                || !dynamic_split_panes.is_empty()
            {
                let mut store = self.widget_state.borrow_mut();
                for key in content_hosts {
                    if let Some(st) = store.get_mut::<ContentTransitionHostState>(key) {
                        let outcome = st.tick_detailed(step, policy);
                        if outcome.structural_changed {
                            layout_changed = true;
                            paint_changed = true;
                        }
                        if outcome.needs_continuous {
                            still_continuous = true;
                        }
                        if let Some(ms) = outcome.next_discrete_wake_ms {
                            next_discrete_wake_ms =
                                Some(next_discrete_wake_ms.map_or(ms, |prev| prev.min(ms)));
                        }
                        if outcome.needs_continuous || outcome.next_discrete_wake_ms.is_some() {
                            next_content_hosts.push(key);
                        }
                    }
                }
                for key in loading_scopes {
                    if let Some(st) = store.get_mut::<LoadingScopeState>(key) {
                        let outcome = st.tick_detailed(step, policy);
                        if outcome.structural_changed {
                            layout_changed = true;
                            paint_changed = true;
                        }
                        if outcome.needs_continuous {
                            still_continuous = true;
                        }
                        if let Some(ms) = outcome.next_discrete_wake_ms {
                            next_discrete_wake_ms =
                                Some(next_discrete_wake_ms.map_or(ms, |prev| prev.min(ms)));
                        }
                        if outcome.needs_continuous || outcome.next_discrete_wake_ms.is_some() {
                            next_loading_scopes.push(key);
                        }
                    }
                }
                for key in tabs_keys {
                    if let Some(st) = store.get_mut::<unbound_widgets::TabsState>(key) {
                        let was_anim = st.is_animating();
                        let still_anim = st.advance_with_policy(step, policy);
                        if was_anim || still_anim {
                            paint_changed = true;
                        }
                        if still_anim {
                            still_continuous = true;
                            next_tabs.push(key);
                        }
                    }
                }
                for (key, desc) in nav_views {
                    if let Some(st) = store.get_mut::<unbound_widgets::NavigationViewState>(key) {
                        let was_anim = st.is_animating();
                        let still_anim = st.tick_with_policy(step, &desc, policy);
                        if was_anim || still_anim {
                            layout_changed = true;
                            paint_changed = true;
                        }
                        if still_anim {
                            still_continuous = true;
                            next_nav_views.push((key, desc));
                        }
                    }
                }
                for key in collapsible_panes {
                    let is_frozen = store.is_key_frozen(key);
                    if let Some(st) = store.get_mut::<CollapsiblePaneRuntimeState>(key) {
                        if is_frozen {
                            let _ = st.snap_to_target();
                            continue;
                        }
                        let outcome = st.step(step, policy);
                        if outcome.needs_layout {
                            layout_changed = true;
                            paint_changed = true;
                        } else if outcome.changed {
                            zero_layout_paint_changed = true;
                        }
                        if outcome.still_animating {
                            still_continuous = true;
                            next_collapsible_panes.push(key);
                        }
                        if let Some((target_open, Some(cb))) = outcome.settled {
                            pane_settled_callbacks.push((target_open, cb));
                        }
                    }
                }
                for key in drawers {
                    let is_frozen = store.is_key_frozen(key);
                    if let Some(st) = store.get_mut::<unbound_widgets::DrawerState>(key) {
                        if is_frozen {
                            st.snap_to(st.target() >= 0.5);
                            continue;
                        }
                        let changed = st.step_with_policy(step, policy);
                        let still_anim = st.is_animating();
                        if changed || still_anim {
                            layout_changed = true;
                            paint_changed = true;
                        }
                        if still_anim {
                            still_continuous = true;
                            next_drawers.push(key);
                        }
                    }
                }
                for key in panel_stacks {
                    let is_frozen = store.is_key_frozen(key);
                    if let Some(st) = store.get_mut::<PanelStackRuntimeState>(key) {
                        let items = st.items.clone();
                        let eff_policy = if is_frozen {
                            MotionPolicy::reduced()
                        } else {
                            policy
                        };
                        let outcome = st.state.tick_with_policy(step, eff_policy, &items);
                        if outcome.relayout {
                            layout_changed = true;
                        }
                        if outcome.repaint || outcome.relayout {
                            paint_changed = true;
                        }
                        if !is_frozen && outcome.keep_animating {
                            still_continuous = true;
                            next_panel_stacks.push(key);
                        }
                    }
                }
                for key in presence_motions {
                    let is_frozen = store.is_key_frozen(key);
                    if let Some(st) = store.get_mut::<PresenceRuntimeState>(key) {
                        if is_frozen {
                            let _ = st.snap_to_target();
                            continue;
                        }
                        let outcome =
                            st.step(step, policy, unbound_anim::PresenceSuppressionReason::NONE);
                        if outcome.changed {
                            zero_layout_paint_changed = true;
                        }
                        if outcome.still_animating {
                            still_continuous = true;
                            next_presence_motions.push(key);
                        }
                        if let Some((target_open, Some(cb))) = outcome.settled {
                            pane_settled_callbacks.push((target_open, cb));
                        }
                    }
                }
                for key in dynamic_split_panes {
                    let is_frozen = store.is_key_frozen(key);
                    if let Some(st) = store.get_mut::<DynamicSplitPanesRuntimeState>(key) {
                        if is_frozen {
                            let _ = st.snap_all();
                            continue;
                        }
                        let (changed, still_anim, needs_layout) = st.step(step, policy);
                        if needs_layout {
                            layout_changed = true;
                            paint_changed = true;
                        } else if changed {
                            zero_layout_paint_changed = true;
                        }
                        if still_anim {
                            still_continuous = true;
                            next_dynamic_split_panes.push(key);
                        }
                    }
                }
            }
            for (target_open, cb) in pane_settled_callbacks {
                cb(target_open);
            }
            {
                let mut anims = self.active_content_animations.borrow_mut();
                anims.content_hosts = next_content_hosts;
                anims.loading_scopes = next_loading_scopes;
                anims.tabs = next_tabs;
                anims.nav_views = next_nav_views;
                anims.collapsible_panes = next_collapsible_panes;
                anims.drawers = next_drawers;
                anims.panel_stacks = next_panel_stacks;
                anims.presence_motions = next_presence_motions;
                anims.dynamic_split_panes = next_dynamic_split_panes;
                anims.has_continuous = still_continuous;
                anims.loading_discrete_wake =
                    next_discrete_wake_ms.map(|ms| Duration::from_millis(u64::from(ms.max(1))));
            }
            if still_continuous {
                self.last_tick_keep_animating = true;
            }
            if layout_changed {
                let flags = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                self.force_rebuild = true;
                self.mark(flags);
                content_anim_dirty = content_anim_dirty.merge(flags);
            } else if paint_changed {
                self.force_rebuild = true;
                self.mark(DirtyFlags::PAINT);
                content_anim_dirty = content_anim_dirty.merge(DirtyFlags::PAINT);
            } else if zero_layout_paint_changed {
                self.mark(DirtyFlags::PAINT);
                content_anim_dirty = content_anim_dirty.merge(DirtyFlags::PAINT);
            }
        }
        if step > 0.0 {
            let lt_step = self.layout_transitions.step(step, self.ctx.motion_policy);
            if lt_step.any_changed || lt_step.active || lt_step.converged_this_frame {
                self.mark(DirtyFlags::PAINT);
                content_anim_dirty = content_anim_dirty.merge(DirtyFlags::PAINT);
            }
            if self.inspector.enabled() && self.inspector.devtools().has_active_layout_transitions()
            {
                self.mark(DirtyFlags::PAINT);
                content_anim_dirty = content_anim_dirty.merge(DirtyFlags::PAINT);
            }
            let om_step = self.overlay_motion.tick(step, self.ctx.motion_policy);
            if om_step.any_changed || om_step.active || om_step.converged_this_frame {
                self.mark(DirtyFlags::PAINT);
                content_anim_dirty = content_anim_dirty.merge(DirtyFlags::PAINT);
            }
            let icon_step = self
                .icon_motions
                .step(step, self.time, self.ctx.motion_policy);
            if icon_step.repaint || icon_step.converged_this_frame {
                let all_icon_motions_retained = !self.retained_anim_slots.is_empty()
                    && self.icon_motions.all_step_dirty_owners_in(|owner| {
                        self.retained_anim_slots.iter().any(|s| s.key == owner)
                    });
                let can_keep_tier2 = all_icon_motions_retained
                    && !self.force_rebuild
                    && (self.dirty == DirtyFlags::NONE
                        || (self.dirty == DirtyFlags::PAINT && self.only_builtin_anim_dirty));
                if can_keep_tier2 {
                    self.dirty = DirtyFlags::PAINT;
                    self.only_builtin_anim_dirty = true;
                } else {
                    self.mark(DirtyFlags::PAINT);
                }
                content_anim_dirty = content_anim_dirty.merge(DirtyFlags::PAINT);
            }
        } else {
            self.icon_motions.sync_clock(self.time);
        }
        content_anim_dirty
    }

    pub fn icon_atlas_mut(&mut self) -> &mut unbound_icons::IconAtlas {
        &mut self.icon_atlas
    }

    #[must_use]
    pub fn icon_atlas_stats(&self) -> unbound_icons::IconAtlasStats {
        self.icon_atlas.stats()
    }

    pub fn clear_icon_atlas(&mut self) {
        self.icon_atlas.clear();
    }

    pub fn clear_deferred_gpu_queues(&mut self) {
        self.deferred_atlas_uploads.clear();
        self.deferred_external_texture_ops.clear();
        self.deferred_managed_external_texture_ops.clear();
        self.deferred_bc7_ops.clear();
        self.deferred_tile_atlas_ops.clear();
        self.deferred_scene_upload_whole = false;
        self.deferred_aux_changed = false;
    }

    pub fn requeue_atlas_uploads(&mut self, uploads: Vec<AtlasUpload>) {
        if !uploads.is_empty() {
            self.deferred_atlas_uploads.extend(uploads);
        }
    }

    #[must_use]
    pub const fn scene_revision(&self) -> u64 {
        self.scene_revision
    }

    pub fn step_logic_frame(&mut self, dt: f32) -> FrameReport {
        let mut report = self.frame(dt);
        if !report.atlas_uploads.is_empty() {
            self.deferred_atlas_uploads
                .append(&mut report.atlas_uploads);
        }
        if !report.external_texture_ops.is_empty() {
            self.deferred_external_texture_ops
                .append(&mut report.external_texture_ops);
        }
        if !report.managed_external_texture_ops.is_empty() {
            self.deferred_managed_external_texture_ops
                .append(&mut report.managed_external_texture_ops);
        }
        if !report.bc7_ops.is_empty() {
            self.deferred_bc7_ops.append(&mut report.bc7_ops);
        }
        if !report.tile_atlas_ops.is_empty() {
            self.deferred_tile_atlas_ops
                .append(&mut report.tile_atlas_ops);
        }
        if !matches!(report.diff, SceneDiff::Identical) {
            self.deferred_scene_upload_whole = true;
        }
        if report.aux_changed {
            self.deferred_aux_changed = true;
        }
        report
    }

    fn apply_deferred_scene_sync(&mut self, mut report: FrameReport) -> FrameReport {
        let deferred_whole = core::mem::take(&mut self.deferred_scene_upload_whole);
        let deferred_aux = core::mem::take(&mut self.deferred_aux_changed);
        if deferred_whole {
            report.diff = SceneDiff::Whole;
            report.bytes = report.diff.bytes(report.primitives);
            report.damage_rect = None;
            self.last_damage_rect = None;
        }
        if deferred_aux {
            report.aux_changed = true;
            report.damage_rect = None;
            self.last_damage_rect = None;
        }
        report
    }

    fn take_external_texture_ops_merged(&mut self) -> Vec<ExternalTextureOp> {
        let mut ops = core::mem::take(&mut self.deferred_external_texture_ops);
        ops.extend(self.asset_hub.take_external_texture_ops());
        ops
    }

    fn take_managed_external_texture_ops_merged(&mut self) -> Vec<ManagedExternalTextureOp> {
        let mut ops = core::mem::take(&mut self.deferred_managed_external_texture_ops);
        ops.extend(self.asset_hub.take_managed_external_texture_ops());
        ops
    }

    fn take_bc7_ops_merged(&mut self) -> Vec<Bc7GpuOp> {
        let mut ops = core::mem::take(&mut self.deferred_bc7_ops);
        ops.extend(self.asset_hub.take_bc7_ops());
        ops
    }

    fn take_tile_atlas_ops_merged(&mut self) -> Vec<TileAtlasOp> {
        let mut ops = core::mem::take(&mut self.deferred_tile_atlas_ops);
        ops.extend(self.asset_hub.take_tile_atlas_ops());
        ops
    }

    fn collect_atlas_uploads(&mut self) -> Vec<AtlasUpload> {
        let mut uploads = core::mem::take(&mut self.deferred_atlas_uploads);
        uploads.extend(self.asset_hub.take_uploads());
        let glyph_updates = self.glyph_cache.take_updates();
        let uploaded_glyphs = !glyph_updates.is_empty();
        for update in glyph_updates {
            let kind = match update.target {
                unbound_text::AtlasTarget::Coverage => unbound_gpu::atlas::AtlasKind::R8,
                unbound_text::AtlasTarget::Color => unbound_gpu::atlas::AtlasKind::Rgba8,
            };
            uploads.push(AtlasUpload {
                kind,
                layer: update.layer,
                x: update.x,
                y: update.y,
                width: update.width,
                height: update.height,
                data: update.data,
            });
        }
        if self.glyph_cache.note_upload_and_maybe_trim_cpu_raster(
            uploaded_glyphs,
            unbound_text::GlyphCache::DEFAULT_CPU_RASTER_IDLE_TRIM_FRAMES,
        ) {
            let _ = self.text_engine.shrink_cache_idle();
        }
        for upload in self.icon_atlas.take_pending_uploads() {
            let kind = match upload.format {
                unbound_icons::IconAtlasFormat::R8 => unbound_gpu::atlas::AtlasKind::R8,
                unbound_icons::IconAtlasFormat::Rgba8 => unbound_gpu::atlas::AtlasKind::Rgba8,
            };
            uploads.push(AtlasUpload {
                kind,
                layer: upload.layer,
                x: upload.x,
                y: upload.y,
                width: upload.width,
                height: upload.height,
                data: upload.data,
            });
        }
        uploads
    }

    pub(crate) fn sync_icon_atlas_page_sizes(&mut self, atlases: &unbound_gpu::atlas::AtlasSet) {
        sync_icon_atlas_page_sizes_from(&mut self.icon_atlas, atlases);
    }

    pub fn frame(&mut self, dt: f32) -> FrameReport {
        self.sync_devtools_context_overrides();
        self.frame_count = self.frame_count.wrapping_add(1);
        self.overlays.set_frame_id(self.frame_count);
        self.icon_atlas.begin_frame(self.frame_count);
        self.icon_motions.begin_frame(self.frame_count);
        self.advance(dt);
        if self.global_drag_state.is_in_app_data_drag() {
            let now_ms = self.now_ms();
            let next_phase = self.drag_guard.tick(now_ms);
            if next_phase != self.global_drag_state.guard_phase {
                self.global_drag_state.guard_phase = next_phase;
                self.bump_global_drag_generation();
            }
        }
        let mut fonts_changed = false;
        let effective_cjk = self.ctx.effective_cjk_family().map(str::to_owned);
        if effective_cjk != self.applied_cjk_family {
            self.applied_cjk_family = effective_cjk;
            self.text_engine
                .set_cjk_family(self.applied_cjk_family.as_deref());
            fonts_changed = true;
        }
        if self.ctx.ui_font_family != self.applied_ui_font_family
            || self.ctx.mono_font_family != self.applied_mono_font_family
        {
            self.applied_ui_font_family = self.ctx.ui_font_family.clone();
            self.applied_mono_font_family = self.ctx.mono_font_family.clone();
            apply_font_families_to_engine(
                &mut self.text_engine,
                self.applied_ui_font_family.as_deref(),
                self.applied_mono_font_family.as_deref(),
            );
            fonts_changed = true;
        }
        if fonts_changed {
            self.glyph_cache.clear();
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::ALL;
        }
        let current_font_scale = self.ctx.font_scale();
        if (current_font_scale - self.applied_font_scale).abs() > 1e-4 {
            self.applied_font_scale = current_font_scale;
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::ALL;
        }
        let current_surface_context = self.ctx.surface_context();
        if current_surface_context != self.applied_surface_context {
            self.applied_surface_context = current_surface_context;
            self.snapshot_theme_generation = self.snapshot_theme_generation.wrapping_add(1).max(1);
            if let Some(binding) = self.snapshot_cache_pool.as_ref() {
                let _ = binding
                    .pool()
                    .on_theme_changed(self.snapshot_theme_generation);
            }
            self.only_builtin_anim_dirty = false;
            self.dirty |= DirtyFlags::CHROME_PAINT;
        }
        if let Some(settings) = self.ctx.text_settings.take() {
            self.apply_text_settings(&settings);
        }
        self.poll_async();
        self.poll_timers();
        let _ = self.drain_tray_events();
        self.report_tray_heartbeats();
        let current_scale = self.ctx.effective_scale();
        if (current_scale - self.last_effective_scale).abs() > 1e-4 {
            self.last_effective_scale = current_scale;
            let resized_full = self.ctx.sync_viewport_from_physical();
            self.full_viewport = resized_full;
            let content_vp = self.devtools_content_viewport();
            self.last_devtools_content_viewport = content_vp;
            self.ctx.viewport = content_vp.size;
            let _ = self.dispatch(AppEvent::Resize {
                size: content_vp.size,
            });
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::ALL;
        }
        let _ = self.sync_devtools_content_viewport();
        let devtools_open = self.inspector.enabled();
        let devtools_window_state = if !devtools_open {
            unbound_gpu::DevToolsWindowState::Closed
        } else if self.devtools_wants_undocked_window() {
            unbound_gpu::DevToolsWindowState::Undocked
        } else {
            unbound_gpu::DevToolsWindowState::Docked
        };
        let live_effective_scale = self.ctx.effective_scale();
        unbound_gpu::GpuPhaseBreadcrumb::set_effective_scale(live_effective_scale);
        unbound_gpu::GpuPhaseBreadcrumb::set_devtools_window_state(devtools_window_state);
        crate::crash::GLOBAL_FLIGHT_RECORDER.record_frame_state(
            self.frame_count,
            crate::crash::FlightFramePhase::View,
            self.ctx.os_scale,
            self.ctx.ui_scale,
            live_effective_scale,
            [self.ctx.viewport.x, self.ctx.viewport.y],
            [
                self.ctx.physical_viewport.x.round().max(0.0) as u32,
                self.ctx.physical_viewport.y.round().max(0.0) as u32,
            ],
            devtools_open,
            devtools_window_state,
        );
        crate::crash::GLOBAL_FLIGHT_RECORDER
            .sync_gpu_report(unbound_gpu::DeviceLostReport::capture());
        let asset_dirty = self.asset_hub.poll(&mut self.text_engine);
        if asset_dirty != DirtyFlags::NONE {
            self.only_builtin_anim_dirty = false;
        }
        self.dirty = self.dirty.merge(asset_dirty);
        let ctx_dirty = self.ctx.take_pending_dirty_flags();
        if ctx_dirty != DirtyFlags::NONE {
            self.only_builtin_anim_dirty = false;
            self.dirty = self.dirty.merge(ctx_dirty);
            if ctx_dirty.needs_rebuild() {
                self.force_rebuild = true;
            }
        }
        if self.ctx.take_scale_osd_dirty() {
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        }
        self.collect_custom_viewport_requests();
        let dirty = core::mem::replace(&mut self.dirty, DirtyFlags::NONE);
        if dirty == DirtyFlags::NONE && !self.force_rebuild {
            let video_metrics = self.asset_hub.video_surface_metrics();
            let mut viewport_resize_count = 0u32;
            if self.custom_viewport_scale_dirty {
                self.custom_viewport_scale_dirty = false;
                for entry in &mut self.custom_viewport_last_entries {
                    if let Some(&override_scale) = self
                        .custom_viewport_render_scale_overrides
                        .get(&entry.viewport_id)
                    {
                        let clamped = unbound_gpu::clamp_render_scale(override_scale);
                        entry.render_scale = clamped;
                        let new_phys = unbound_gpu::compute_viewport_physical_extent(
                            entry.logical_rect.size.x,
                            entry.logical_rect.size.y,
                            entry.effective_scale,
                            clamped,
                        );
                        entry.physical_size = new_phys;
                        if let Some(phys) = new_phys {
                            let prev = self
                                .custom_viewport_last_physical
                                .insert(entry.viewport_id, phys);
                            if prev != Some(phys) {
                                viewport_resize_count = viewport_resize_count.saturating_add(1);
                            }
                        }
                    }
                }
            }
            let custom_viewports = self.custom_viewport_last_entries.clone();
            let active_custom_viewports = custom_viewports.len();
            let viewport_pass_dispatches =
                core::mem::take(&mut self.custom_viewport_pending_dispatches);
            if viewport_resize_count > 0 || viewport_pass_dispatches > 0 {
                self.active_preview_custom_viewport_epoch =
                    self.active_preview_custom_viewport_epoch.wrapping_add(1);
            }
            if self.asset_hub.finish_bc7_frame_lru() {
                self.dirty = self.dirty.merge(DirtyFlags::PAINT);
                self.only_builtin_anim_dirty = false;
            }
            self.last_damage_rect = Some(unbound_gpu::damage::DamageRect::EMPTY);
            self.last_cpu_redraw_tier = CpuRedrawTier::Skipped;
            let report = FrameReport {
                diff: SceneDiff::Identical,
                damage_rect: Some(unbound_gpu::damage::DamageRect::EMPTY),
                cpu_redraw_tier: CpuRedrawTier::Skipped,
                dirty,
                primitives: self.collector.primitives.len(),
                bytes: 0,
                aux_changed: false,
                backdrops: self.backdrops.clone(),
                atlas_uploads: self.collect_atlas_uploads(),
                external_texture_ops: self.take_external_texture_ops_merged(),
                managed_external_texture_ops: self.take_managed_external_texture_ops_merged(),
                video_surface_ops: Vec::new(),
                texture_blurs: self.last_texture_blurs.clone(),
                video_frame_upload_count: video_metrics.frame_upload_count,
                video_frame_dropped_count: video_metrics.frame_dropped_count,
                active_video_surfaces: video_metrics.active_surfaces,
                video_vram_bytes: video_metrics.vram_bytes,
                video_eviction_count: video_metrics.eviction_count,
                video_upload_tier: video_metrics.upload_tier,
                custom_viewports,
                active_custom_viewports,
                viewport_pass_dispatches,
                viewport_resize_count,
                bc7_active_pages: self.asset_hub.bc7_active_pages(),
                bc7_vram_bytes: self.asset_hub.bc7_vram_bytes(),
                bc7_uploads_this_frame: self.asset_hub.bc7_uploads_this_frame(),
                bc7_pending_uploads: self.asset_hub.bc7_pending_uploads(),
                bc7_eviction_count: self.asset_hub.bc7_eviction_count(),
                bc7_fallback_active: self.asset_hub.bc7_fallback_active(),
                bc7_ops: self.take_bc7_ops_merged(),
                tile_atlas_ops: self.take_tile_atlas_ops_merged(),
            };
            return self.apply_deferred_scene_sync(report);
        }

        if dirty.is_theme_lut_only()
            && !self.force_rebuild
            && self.layout_initialized
            && !self.inspector.enabled()
        {
            self.only_builtin_anim_dirty = false;
            self.last_frame_cpu_timing.view_ms = 0.0;
            self.last_frame_cpu_timing.layout_ms = 0.0;
            self.last_frame_cpu_timing.upload_ms = 0.0;
            self.last_layout_stats = LayoutStats::default();
            self.last_frame_ran_layout = false;
            self.last_damage_rect = None;
            self.last_cpu_redraw_tier = CpuRedrawTier::Tier1ZeroLayout;
            self.tier1_zero_layout_frames = self.tier1_zero_layout_frames.saturating_add(1);
            self.hit_router_skipped_frames = self.hit_router_skipped_frames.saturating_add(1);
            self.diff = SceneDiff::Identical;
            let video_metrics = self.asset_hub.video_surface_metrics();
            let custom_viewports = self.custom_viewport_last_entries.clone();
            let active_custom_viewports = custom_viewports.len();
            let viewport_pass_dispatches =
                core::mem::take(&mut self.custom_viewport_pending_dispatches);
            let viewport_resize_count =
                core::mem::take(&mut self.custom_viewport_frame_resize_count);
            if viewport_resize_count > 0 || viewport_pass_dispatches > 0 {
                self.active_preview_custom_viewport_epoch =
                    self.active_preview_custom_viewport_epoch.wrapping_add(1);
            }
            if self.asset_hub.finish_bc7_frame_lru() {
                self.dirty = self.dirty.merge(DirtyFlags::PAINT);
            }
            let report = FrameReport {
                diff: SceneDiff::Identical,
                damage_rect: None,
                cpu_redraw_tier: CpuRedrawTier::Tier1ZeroLayout,
                dirty,
                primitives: self.collector.primitives.len(),
                bytes: 0,
                aux_changed: false,
                backdrops: self.backdrops.clone(),
                atlas_uploads: self.collect_atlas_uploads(),
                external_texture_ops: self.take_external_texture_ops_merged(),
                managed_external_texture_ops: self.take_managed_external_texture_ops_merged(),
                video_surface_ops: Vec::new(),
                texture_blurs: self.last_texture_blurs.clone(),
                video_frame_upload_count: video_metrics.frame_upload_count,
                video_frame_dropped_count: video_metrics.frame_dropped_count,
                active_video_surfaces: video_metrics.active_surfaces,
                video_vram_bytes: video_metrics.vram_bytes,
                video_eviction_count: video_metrics.eviction_count,
                video_upload_tier: video_metrics.upload_tier,
                custom_viewports,
                active_custom_viewports,
                viewport_pass_dispatches,
                viewport_resize_count,
                bc7_active_pages: self.asset_hub.bc7_active_pages(),
                bc7_vram_bytes: self.asset_hub.bc7_vram_bytes(),
                bc7_uploads_this_frame: self.asset_hub.bc7_uploads_this_frame(),
                bc7_pending_uploads: self.asset_hub.bc7_pending_uploads(),
                bc7_eviction_count: self.asset_hub.bc7_eviction_count(),
                bc7_fallback_active: self.asset_hub.bc7_fallback_active(),
                bc7_ops: self.take_bc7_ops_merged(),
                tile_atlas_ops: self.take_tile_atlas_ops_merged(),
            };
            return self.apply_deferred_scene_sync(report);
        }

        let only_builtin_anim = core::mem::replace(&mut self.only_builtin_anim_dirty, false);
        let tier2_eligible = only_builtin_anim
            && dirty == DirtyFlags::PAINT
            && !self.force_rebuild
            && self.layout_initialized
            && !self.retained_anim_slots.is_empty()
            && !self.inspector.enabled()
            && !self.debug_sanitizers
            && !(self.performance.managed_overlay && self.performance.is_overlay_visible())
            && self.last_host_offset == Vec2::ZERO
            && !self.ctx.is_scale_osd_visible()
            && !self.animation_demand.borrow().has_continuous();
        if tier2_eligible {
            if let Some(report) = self.try_tier2_direct_patch_frame(dirty) {
                return self.apply_deferred_scene_sync(report);
            }
            self.tier2_fallback_count = self.tier2_fallback_count.saturating_add(1);
        }

        self.sync_focus_context();

        let mut pass_dirty = dirty;
        let mut view_elapsed_ms = 0.0_f32;
        let mut layout_elapsed_ms = 0.0_f32;
        let mut custom_scale_osd_drawn = false;
        let mut frame_topology_changed = false;
        self.memo_cache.begin_frame(self.frame_count);
        for convergence_pass in 0..2u8 {
            let scale_osd_frame_snapshot = self.ctx.scale_osd_frame();
            let view_started = Instant::now();
            self.memo_cache.begin_pass();
            self.scope_shortcut_contexts.clear();
            self.pointer_target_contexts.clear();
            self.asset_hub.begin_bc7_view_pass();
            if convergence_pass == 0 && !self.collector.primitives.is_empty() {
                self.prev_frame_snapshot_source
                    .capture_from(&self.collector);
            }
            self.collector.begin_frame(ROOT);
            self.compare_diff_params.clear();
            self.collector
                .set_surface_context(self.ctx.surface_context());
            self.collector
                .set_outline_metrics(self.ctx.outline_metrics());
            self.collector
                .set_focus_visual_policy(self.ctx.focus_visual_policy());
            self.pending.clear();
            self.semantic_intents.clear();
            self.semantic_regions.clear();
            if convergence_pass == 0 {
                self.widget_state.borrow_mut().begin_frame();
            }
            for old_ephemeral in self.ephemeral_nodes.drain(..) {
                if self.world.get(old_ephemeral).is_some() {
                    self.world.remove(old_ephemeral);
                }
            }
            self.seen_keys.clear();
            self.declared_children.clear();
            let root = self.world.root();
            self.world.set_desc(
                root,
                RawNodeDesc::container().size(self.ctx.viewport.x, self.ctx.viewport.y),
            );

            let had_title_bar_binding = !self.title_bar_bindings.is_empty();
            self.title_bar_bindings.clear();
            self.title_bar_binding_seq = 0;
            self.title_bar_slot_shields.clear();
            self.form_bindings.clear();
            self.bound_action_keys.clear();
            self.registered_selects.clear();
            self.pending_resizable_modals.clear();
            let _ = self.poll_pending_path_picker_drop();
            self.registered_path_pickers.clear();
            self.registered_path_pickers_meta.clear();
            self.path_picker_inputs.clear();
            self.managed_path_pickers.clear();
            self.path_picker_descs.clear();
            let blocked_path_picker_roots: Vec<u64> = self
                .path_picker_drop_targets
                .iter()
                .filter(|t| t.blocked_by_modal)
                .map(|t| t.root_key)
                .collect();
            let prev_select_popup_keys: Vec<u64> = self
                .active_select_popups
                .iter()
                .map(|popup| select_popup_key(popup.select_key))
                .collect();
            self.active_select_popups.clear();
            self.dismissed_select_popups.clear();
            let mut hovered_ancestors = [0u64; 8];
            let router_ancestors = self.router.hovered_ancestors();
            let hovered_ancestors_len = router_ancestors.len().min(hovered_ancestors.len());
            hovered_ancestors[..hovered_ancestors_len]
                .copy_from_slice(&router_ancestors[..hovered_ancestors_len]);
            let effective_pressed = self.effective_pressed_node();
            let (pressed_ancestors, pressed_ancestors_len) =
                self.pressed_ancestors_for(effective_pressed);
            let view_ctx = ViewContext {
                viewport: self.ctx.viewport,
                theme: self.ctx.theme,
                motion_policy: self.ctx.motion_policy,
                loading_feedback_policy: self.ctx.loading_feedback_policy,
                theme_transition: self.ctx.theme_transition,
                theme_transition_remaining_secs: self.ctx.theme_transition_remaining_secs,
                hovered: self.router.hover(),
                hovered_ancestors,
                hovered_ancestors_len: hovered_ancestors_len as u8,
                pressed: effective_pressed,
                pressed_ancestors,
                pressed_ancestors_len,
                focused: self.ctx.focused_raw(),
                focus_visible: self.ctx.focus_visual_active && self.ctx.window_focused,
                force: self.force_rebuild,
                window_maximized: self.ctx.window_maximized,
                window_focused: self.ctx.window_focused,
                window_always_on_top: self.ctx.window_always_on_top,
                window_fullscreen: self.ctx.window_fullscreen,
                backdrop_active: self.ctx.backdrop_active,
                active_title_bar_height: self.ctx.active_title_bar_height,
                active_caption_buttons_width: self.ctx.active_caption_buttons_width,
                locale: self.ctx.i18n.borrow().active_locale_enum(),
                direction: self.ctx.i18n.borrow().direction(),
                date_time_format_fingerprint: self.ctx.date_time_format_fingerprint(),
                os_scale: self.ctx.os_scale,
                elapsed_secs: self.time,
                ui_scale: self.ctx.ui_scale,
                effective_scale: self.ctx.effective_scale(),
                scale_osd_remaining: self.ctx.scale_osd_remaining,
                font_scale: self.ctx.font_scale(),
                shimmer_phase: self.shimmer_phase,
                spinner_phase: self.spinner_phase,
                active_drag_kind: self.global_drag_state.kind,
                drag_generation: self.global_drag_state.generation,
                has_resolved_theme: self.ctx.resolved_theme().is_some(),
                floating_metrics: self.ctx.floating_metrics(),
                floating_surface: self.ctx.floating_surface(),
                tab_active_style: self.ctx.tab_active_style(),
                canvas_toolbar_style: self
                    .ctx
                    .widget_style(unbound_widgets::WidgetStyleKind::CanvasToolbar),
            };
            self.glyph_cache.begin_frame(self.frame_count);
            let mut declared_overlays = FxHashSet::default();
            let mut overlay_pending_ranges = Vec::new();
            self.pending_flyout_placements.clear();
            self.pending_frame_exclusion_zones.clear();
            let mut workspace_pending_ranges = Vec::new();
            let prev_window_overlay_key = self.window_content_overlay.begin_frame();
            let event_sender = self.ctx.event_sender();
            if !self.ctx.window_focused || self.has_tooltip_blocking_overlay() {
                let now_ms = self.now_ms();
                let _ = self.managed_tooltip.hide(&mut self.timers, now_ms);
            }
            self.managed_tooltip.registered_anchors.clear();
            let active_managed_tooltip_anchor = self.managed_tooltip.visible_anchor();
            let _ = self.flush_scroll_commands();
            self.active_settings_expanders.borrow_mut().clear();
            self.active_panel_stacks.borrow_mut().clear();
            self.animation_demand.borrow_mut().clear();
            self.active_content_animations.borrow_mut().clear();
            self.last_frame_text_arena.clear();
            let mut view = ViewBuilder {
                collector: &mut self.collector,
                prev_frame_snapshot_source: &self.prev_frame_snapshot_source,
                compare_diff_params: &mut self.compare_diff_params,
                ctx: view_ctx,
                world: &mut self.world,
                assets: &mut self.asset_hub,
                parent: root,
                pending: &mut self.pending,
                widget_state: Rc::clone(&self.widget_state),
                scroll_areas: Rc::clone(&self.ctx.scroll_areas),
                active_settings_expanders: Rc::clone(&self.active_settings_expanders),
                active_panel_stacks: Rc::clone(&self.active_panel_stacks),
                animation_demand: Rc::clone(&self.animation_demand),
                active_content_animations: Rc::clone(&self.active_content_animations),
                pointer: self.ctx.pointer,
                i18n: Rc::clone(&self.ctx.i18n),
                node_keys: &mut self.node_keys,
                sub_widget_rects: &self.sub_widget_rects,
                layout_revision: self.layout_revision,
                seen_keys: &mut self.seen_keys,
                declared_children: &mut self.declared_children,
                ephemeral_nodes: &mut self.ephemeral_nodes,
                scope_shortcut_contexts: &mut self.scope_shortcut_contexts,
                pointer_target_contexts: &mut self.pointer_target_contexts,
                title_bar_bindings: &mut self.title_bar_bindings,
                title_bar_binding_seq: &mut self.title_bar_binding_seq,
                title_bar_slot_shields: &mut self.title_bar_slot_shields,
                semantic_intents: &mut self.semantic_intents,
                semantic_regions: &mut self.semantic_regions,
                frame_text_arena: &mut self.last_frame_text_arena,
                event_sender,
                depth: 0,
                z_base: 0,
                key_scope: KeyScope::root(),
                key_scope_stack: Vec::new(),
                root_key_seq: 0,
                form_bindings: &mut self.form_bindings,
                bound_action_keys: &mut self.bound_action_keys,
                registered_selects: &mut self.registered_selects,
                active_select_popups: &mut self.active_select_popups,
                registered_path_pickers: &mut self.registered_path_pickers,
                registered_path_pickers_meta: &mut self.registered_path_pickers_meta,
                path_picker_inputs: &mut self.path_picker_inputs,
                managed_path_pickers: &mut self.managed_path_pickers,
                path_picker_descs: &mut self.path_picker_descs,
                path_completion_cache: &self.path_completion_cache,
                path_picker_persisted_history: &self.path_picker_persisted_history,
                global_drag_state: &self.global_drag_state,
                blocked_path_picker_roots: &blocked_path_picker_roots,
                overlays: &mut self.overlays,
                focus: &mut self.focus,
                declared_overlays: &mut declared_overlays,
                overlay_pending_ranges: &mut overlay_pending_ranges,
                pending_flyout_placements: &mut self.pending_flyout_placements,
                avoidance_exclusion_zones: &mut self.pending_frame_exclusion_zones,
                window_content_overlay: &mut self.window_content_overlay,
                workspace_pending_ranges: &mut workspace_pending_ranges,
                in_tooltip_overlay: false,
                overlay_primary_cta_scope: None,
                in_settings_trailing_slot: false,
                managed_tooltip_anchors: &mut self.managed_tooltip.registered_anchors,
                active_managed_tooltip_anchor,
                text_engine: &mut self.text_engine,
                glyph_cache: &mut self.glyph_cache,
                icon_atlas: &mut self.icon_atlas,
                icon_motions: &mut self.icon_motions,
                atlas_clock: self.frame_count,
                canvas_camera_override: None,
                devtools_top_inset_hint: None,
                extra_atlas_uploads: &mut self.deferred_atlas_uploads,
                memo_cache: &mut self.memo_cache,
                popup_resize_session: &self.popup_resize_session,
                pending_resizable_modals: &mut self.pending_resizable_modals,
                opaque_surface_depth: 0,
                app_ctx: &self.ctx,
                owner_scope_stack: Vec::new(),
                transition_scope: TransitionScopeContext::new(),
            };
            crate::crash::record_breadcrumb(
                self.frame_count,
                "view",
                format!(
                    "viewport={}x{}",
                    self.ctx.viewport.x.max(0.0) as u32,
                    self.ctx.viewport.y.max(0.0) as u32
                ),
            );
            if let Some(proxy_content) = self.drag_proxy_content.clone() {
                Self::emit_drag_proxy_view(&mut view, self.ctx.viewport, proxy_content);
            } else {
                self.app.view(&self.state, &mut view);
            }
            view.render_open_select_popups();
            custom_scale_osd_drawn = if let Some(ref osd_frame) = scale_osd_frame_snapshot {
                self.app.draw_scale_osd(&self.state, osd_frame, &mut view)
            } else {
                false
            };
            let canvas_camera_override = view.canvas_camera_override;
            let devtools_top_inset_hint = view.devtools_top_inset_hint;
            drop(view);
            {
                let mut anims = self.active_content_animations.borrow_mut();
                for key in anims.ready_scroll_keys.drain(..) {
                    self.scroll_persistence.mark_content_ready(&key);
                }
            }
            for prev_key in prev_select_popup_keys {
                let still_open = self
                    .active_select_popups
                    .iter()
                    .any(|popup| select_popup_key(popup.select_key) == prev_key);
                if !still_open {
                    self.overlays.unregister_layer_overlay(prev_key);
                }
            }
            if let Some(binding) = self.primary_title_bar_binding() {
                self.ctx.active_title_bar_height = binding.height;
                self.ctx.active_caption_buttons_width = binding.caption_buttons_width;
            } else if had_title_bar_binding {
                self.ctx.active_title_bar_height = 0.0;
                self.ctx.active_caption_buttons_width = 0.0;
            }
            if let Some(cam_opt) = canvas_camera_override {
                self.ctx.canvas_camera = cam_opt;
            }
            if self.devtools_top_inset_override.is_none() {
                self.inspector.devtools_mut().top_inset = devtools_top_inset_hint.unwrap_or(0.0);
            }
            if let Some(prev_key) = prev_window_overlay_key {
                let still_active = self
                    .window_content_overlay
                    .active()
                    .is_some_and(|active| active.key == prev_key);
                if !still_active {
                    self.overlays.unregister_layer_overlay(prev_key);
                }
            }
            self.finalize_declared_overlays(
                &declared_overlays,
                &overlay_pending_ranges,
                &workspace_pending_ranges,
            );
            let mut vanished_any = false;
            if self.seen_keys.len() < self.node_keys.len() {
                self.vanished_nodes_scratch.clear();
                self.vanished_nodes_scratch.extend(
                    self.node_keys
                        .iter()
                        .filter(|(k, _)| !self.seen_keys.contains(k))
                        .map(|(&k, &v)| (k, v)),
                );
                for (k, node) in self.vanished_nodes_scratch.drain(..) {
                    self.node_keys.remove(&k);
                    if self.world.get(node).is_some() {
                        self.world.remove(node);
                        vanished_any = true;
                    }
                }
            }
            if self.form_bindings.sync_state_count() > 0 {
                let _ = self.form_bindings.retain_mounted_keys(&self.seen_keys);
            }
            let mut reordered_any = false;
            for (parent, desired) in self.declared_children.drain() {
                if self.world.sync_children_order(parent, &desired) {
                    reordered_any = true;
                }
            }
            frame_topology_changed |= self.world.topology_dirty() || reordered_any || vanished_any;
            view_elapsed_ms += view_started.elapsed().as_secs_f32() * 1000.0;
            crate::crash::GLOBAL_FLIGHT_RECORDER.set_phase(crate::crash::FlightFramePhase::Layout);
            crate::crash::record_breadcrumb(
                self.frame_count,
                "layout",
                format!("nodes={}", self.world.len()),
            );
            let layout_started = Instant::now();
            self.collector.set_viewport(Rect::new(
                0.0,
                0.0,
                self.ctx.viewport.x,
                self.ctx.viewport.y,
            ));
            self.layout_pending(pass_dirty.contains(DirtyFlags::LAYOUT) || reordered_any);
            if self.performance.managed_overlay
                && self.performance.is_overlay_visible()
                && !self.performance.click_through
            {
                for &(anchor_key, _, _) in &self.performance.tooltip_anchors {
                    self.managed_tooltip
                        .registered_anchors
                        .insert(anchor_key, unbound_widgets::TOOLTIP_DELAY_MS as u64);
                }
            } else {
                self.performance.tooltip_anchors.clear();
            }
            self.reconcile_managed_tooltip_after_view();
            self.sync_native_popups();
            layout_elapsed_ms += layout_started.elapsed().as_secs_f32() * 1000.0;
            let focus_reconciled = self.reconcile_focus_tree();
            if let Some(focused_id) = self.focus.focused() {
                let show_focus_ring = self.focus.focus_visual(focused_id).show_focus_ring;
                let drew_scope = self.collector.apply_self_focusable_scope_adorner_fallback(
                    focused_id,
                    show_focus_ring,
                    4.0,
                );
                if !drew_scope {
                    self.collector.apply_focus_node_adorner_fallback(
                        focused_id,
                        show_focus_ring,
                        4.0,
                    );
                }
            }
            let bring_into_view_moved = self.process_pending_bring_into_view();
            if convergence_pass == 0 {
                let path_picker_repass = self.reconcile_adaptive_path_pickers();
                let panel_stack_repass = self.reconcile_panel_stack_viewports();
                let layout_query = LayoutQuery {
                    mounted_widgets: &self.mounted_widgets,
                    sub_widget_rects: &self.sub_widget_rects,
                    layout_revision: self.layout_revision,
                    node_keys: &self.node_keys,
                    world: &self.world,
                    viewport: self.ctx.viewport,
                    widget_state: &self.widget_state,
                };
                let post_layout_dirty =
                    self.app
                        .on_after_layout(&mut self.state, &layout_query, &mut self.ctx);
                if path_picker_repass || panel_stack_repass || post_layout_dirty != DirtyFlags::NONE
                {
                    pass_dirty = if path_picker_repass || panel_stack_repass {
                        post_layout_dirty.merge(DirtyFlags::ALL)
                    } else {
                        post_layout_dirty
                    };
                    continue;
                }
                if bring_into_view_moved {
                    pass_dirty = DirtyFlags::ALL;
                    continue;
                }
                if focus_reconciled {
                    pass_dirty = DirtyFlags::PAINT;
                    continue;
                }
            }
            break;
        }
        crate::crash::GLOBAL_FLIGHT_RECORDER.set_phase(crate::crash::FlightFramePhase::Paint);
        let _ = self.memo_cache.evict_unseen(self.frame_count);
        let workspace_primitives = self
            .collector
            .primitives
            .iter()
            .filter(|p| {
                unbound_abi::LayerTier::classify(p.depth_u16()) == unbound_abi::LayerTier::Flow
            })
            .count();
        self.window_content_overlay
            .set_last_frame_workspace_primitives(workspace_primitives);
        self.apply_semantic_intents();
        let _ = self
            .collector
            .rebuild_semantic_hierarchy_if_needed(&self.world, frame_topology_changed);
        if !custom_scale_osd_drawn && self.ctx.is_scale_osd_visible() {
            let desc = self.ctx.build_scale_osd_desc();
            let pct_text = self.ctx.scale_osd_state().formatted_percentage();
            let scale = self.ctx.effective_scale();
            let mut text_ctx = unbound_widgets::TextCtx {
                engine: &mut self.text_engine,
                cache: &mut self.glyph_cache,
                atlas_clock: self.frame_count,
                raster_scale: scale,
                caret_blink_visible: true,
            };
            let label_glyphs = text_ctx.shape_line(
                &pct_text,
                desc.reset_rect(),
                desc.recommended_font_size(),
                600,
                unbound_widgets::AlignX::Center,
                unbound_widgets::AlignY::Middle,
            );
            let out = unbound_widgets::emit_scale_osd(
                MANAGED_SCALE_OSD_KEY,
                &desc,
                ControlState::default(),
                &label_glyphs,
            );
            push_resolved_widget_output(
                &mut self.collector,
                MANAGED_SCALE_OSD_KEY,
                out,
                &mut self.icon_atlas,
                &mut text_ctx,
                &mut self.icon_motions,
                self.ctx.motion_policy,
                scale,
                self.ctx.theme == ThemeKind::HighContrast,
            );
        }
        if self.drag_proxy_content.is_none() {
            if let Some((hud_spec, cursor_opt)) = self.active_managed_external_drag_hud_spec() {
                let scale = self.ctx.effective_scale();
                let layout = unbound_widgets::build_drag_hud_layout(&hud_spec);
                let carrier = resolve_drag_hud_carrier(cursor_opt, self.ctx.viewport);
                let prev_carrier = self.active_managed_external_drag_hud_carrier;
                self.active_managed_external_drag_hud_carrier = Some(carrier);

                match carrier {
                    DragHudCarrier::InWindowOverlay => {
                        if prev_carrier == Some(DragHudCarrier::GhostDragProxy) {
                            self.window_commands
                                .push(WindowCommand::CloseDragProxyGhost);
                        }
                        let viewport_rect = Rect::new(
                            0.0,
                            0.0,
                            self.ctx.viewport.x.max(1.0),
                            self.ctx.viewport.y.max(1.0),
                        );
                        let cursor = cursor_opt.unwrap_or_else(|| {
                            Vec2::new(self.ctx.viewport.x * 0.5, self.ctx.viewport.y * 0.5)
                        });
                        let hud_rect = unbound_widgets::position_drag_hud_rect(
                            cursor,
                            layout.preferred_size,
                            &[viewport_rect],
                            unbound_widgets::DRAG_HUD_CURSOR_OFFSET,
                        );
                        let mut text_ctx = unbound_widgets::TextCtx {
                            engine: &mut self.text_engine,
                            cache: &mut self.glyph_cache,
                            atlas_clock: self.frame_count,
                            raster_scale: scale,
                            caret_blink_visible: true,
                        };
                        let out = unbound_widgets::emit_drag_feedback_hud_with_text(
                            &hud_spec,
                            hud_rect,
                            unbound_widgets::DragHudTokens::standard(),
                            &[],
                            &[],
                            Some(&mut text_ctx),
                            unbound_abi::LayerTier::TOP_MOST_BASE.saturating_add(100),
                        );
                        push_resolved_widget_output(
                            &mut self.collector,
                            MANAGED_EXTERNAL_DRAG_HUD_KEY,
                            out,
                            &mut self.icon_atlas,
                            &mut text_ctx,
                            &mut self.icon_motions,
                            self.ctx.motion_policy,
                            scale,
                            self.ctx.theme == ThemeKind::HighContrast,
                        );
                    }
                    DragHudCarrier::GhostDragProxy => {
                        let cursor = cursor_opt.unwrap_or(Vec2::ZERO);
                        let offset = unbound_widgets::DRAG_HUD_CURSOR_OFFSET;
                        let screen_rect = unbound_platform::ScreenRect::new(
                            ((cursor.x + offset.x) * scale).round() as i32,
                            ((cursor.y + offset.y) * scale).round() as i32,
                            (layout.preferred_size.x * scale).round().max(1.0) as u32,
                            (layout.preferred_size.y * scale).round().max(1.0) as u32,
                        );
                        self.window_commands
                            .push(WindowCommand::SyncDragProxyComposite {
                                title: layout.primary_label,
                                screen_rect,
                                visible: true,
                                content: DragProxyContent::hud_only(hud_spec),
                            });
                    }
                }
            } else if self.active_managed_external_drag_hud_carrier.take()
                == Some(DragHudCarrier::GhostDragProxy)
            {
                self.window_commands
                    .push(WindowCommand::CloseDragProxyGhost);
            }
        }
        self.apply_semantic_regions();
        self.sync_a11y_projection();
        self.icon_motions.gc_unseen(self.frame_count);
        self.collector.end_semantic_frame();
        self.dispatch_lifecycle();

        let mut regions = core::mem::take(&mut self.collector.regions);
        self.unhit_bound_action_keys.clear();
        if !self.bound_action_keys.is_empty() {
            let hit_keys: FxHashSet<u64> = regions.iter().map(|region| region.node).collect();
            for &action_key in &self.bound_action_keys {
                if !hit_keys.contains(&action_key) {
                    self.unhit_bound_action_keys.push(action_key);
                }
            }
            if !self.unhit_bound_action_keys.is_empty() {
                self.unhit_bound_action_keys.sort_unstable();
                tracing::warn!(
                    frame = self.frame_count,
                    count = self.unhit_bound_action_keys.len(),
                    keys = ?self.unhit_bound_action_keys,
                    "bound action key emitted zero HitRegion in this frame; call bind_action before container or check POINTER_THROUGH"
                );
            }
        }
        self.hit_owners.clear();
        for (hit_key, owner_key) in core::mem::take(&mut self.collector.hit_owners) {
            if hit_key != owner_key || !self.hit_owners.contains_key(&hit_key) {
                self.hit_owners.insert(hit_key, owner_key);
            }
        }
        self.overlay_hit_owners.clear();
        for (hit_key, overlay_key) in core::mem::take(&mut self.collector.overlay_hit_owners) {
            self.overlay_hit_owners.insert(hit_key, overlay_key);
        }
        self.collect_path_picker_drop_targets();
        self.sync_performance_commands_from_ctx();
        let has_unallocated_backdrop = self
            .collector
            .backdrops
            .iter()
            .any(|b| b.z > 0 && !self.pending_backdrop_split_z.contains_key(&b.node));
        if has_unallocated_backdrop {
            let _ = self.collector.enforce_backdrop_tier_budget();
        }
        let host_ui_primitive_count = self.collector.primitives.len();
        self.host_backdrop_count = self.collector.backdrops.len();
        let host_glyph_count_usize = self
            .collector
            .primitives
            .iter()
            .chain(self.collector.canvas_primitives.iter())
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .count();
        self.host_glyph_count = u32::try_from(host_glyph_count_usize).unwrap_or(u32::MAX);
        self.sync_devtools_perf_consumer();
        let host_content_vp = self.devtools_content_viewport();
        let host_offset = host_content_vp.origin;
        self.last_host_offset = if host_offset.x.abs() > 1e-4 || host_offset.y.abs() > 1e-4 {
            host_offset
        } else {
            Vec2::ZERO
        };
        if host_offset.x.abs() > 1e-4 || host_offset.y.abs() > 1e-4 {
            for prim in &mut self.collector.primitives {
                prim.local_pos[0] += host_offset.x;
                prim.local_pos[1] += host_offset.y;
            }
            for clip in &mut self.collector.clips {
                clip.aabb_clip[0] += host_offset.x;
                clip.aabb_clip[1] += host_offset.y;
                clip.aabb_clip[2] += host_offset.x;
                clip.aabb_clip[3] += host_offset.y;
                if unbound_gpu::is_finite_rounded_clip(clip.rounded_clip_0) {
                    clip.rounded_clip_0[0] += host_offset.x;
                    clip.rounded_clip_0[1] += host_offset.y;
                }
                if unbound_gpu::is_finite_rounded_clip(clip.rounded_clip_1) {
                    clip.rounded_clip_1[0] += host_offset.x;
                    clip.rounded_clip_1[1] += host_offset.y;
                }
            }
            for region in &mut regions {
                region.bounds = region.bounds.translate(host_offset);
                if let Some(clip) = region.clip.as_mut() {
                    clip.rect = clip.rect.translate(host_offset);
                }
            }
            for area in &mut self.scroll_areas {
                area.viewport = area.viewport.translate(host_offset);
            }
            for backdrop in &mut self.collector.backdrops {
                backdrop.rect = backdrop.rect.translate(host_offset);
            }
            for (rect, _) in self.mounted_widgets.values_mut() {
                *rect = rect.translate(host_offset);
            }
            for (rect, _) in self.sub_widget_rects.values_mut() {
                *rect = rect.translate(host_offset);
            }
        }

        let exploded_active = self.exploded_view.is_active();
        let mut exploded_layer_table: Vec<u32> = Vec::new();
        let mut exploded_canvas_layers: Vec<u32> = Vec::new();
        let mut exploded_3d_end_before_canvas: usize = 0;
        let exploded_palette = if exploded_active {
            Some(self.active_palette())
        } else {
            None
        };
        if exploded_active {
            self.exploded_view.last_host_content_vp = host_content_vp;
            if self.exploded_view.is_frozen() && self.exploded_view.frozen_frame.is_some() {
                if let Some(frozen) = self.exploded_view.frozen_frame.as_ref() {
                    self.collector.canvas_primitives.clear();
                    self.collector.primitives = frozen.host_primitives.clone();
                    self.collector.payloads = frozen.host_payloads.clone();
                    self.collector.transforms = frozen.host_transforms.clone();
                    self.collector.clips = frozen.host_clips.clone();
                    self.backdrops = frozen.host_backdrops.clone();
                    regions = frozen.host_regions.clone();
                    exploded_layer_table = frozen.layer_table.clone();
                }
            } else {
                let mut compaction = crate::exploded_view::compact_exploded_layers(
                    &self.exploded_raw_prim_tags,
                    &self.exploded_raw_canvas_tags,
                    &self.exploded_raw_region_tags,
                    self.exploded_view.grouping,
                );
                let has_any_host_prims = !self.collector.primitives.is_empty()
                    || !self.collector.canvas_primitives.is_empty();
                let has_untagged_tail = self.exploded_raw_prim_tags.len()
                    < self.collector.primitives.len()
                    || self.exploded_raw_canvas_tags.len() < self.collector.canvas_primitives.len();
                let need_z16_fallback = (self.exploded_raw_prim_tags.is_empty()
                    && has_any_host_prims)
                    || (compaction.layer_count <= 1
                        && crate::exploded_view::primitives_have_distinct_z16(
                            &self.collector.primitives,
                            &self.collector.canvas_primitives,
                        ));
                if need_z16_fallback {
                    compaction = crate::exploded_view::compact_exploded_layers_from_z16(
                        &self.collector.primitives,
                        &self.collector.canvas_primitives,
                        &regions,
                        self.exploded_view.grouping,
                    );
                } else if has_untagged_tail {
                    compaction = crate::exploded_view::compact_exploded_layers_unified(
                        &self.exploded_raw_prim_tags,
                        &self.exploded_raw_canvas_tags,
                        &self.exploded_raw_region_tags,
                        &self.collector.primitives,
                        &self.collector.canvas_primitives,
                        &regions,
                        self.exploded_view.grouping,
                    );
                }
                self.exploded_view.compaction = compaction;
                if let Some(pal) = exploded_palette.as_ref() {
                    self.exploded_view.analyze_layers(
                        &self.collector.primitives,
                        &self.collector.canvas_primitives,
                        host_content_vp.size,
                        pal,
                    );
                }
                for (idx, region) in regions.iter_mut().enumerate() {
                    if region.layer != unbound_input::DEBUG_LAYER {
                        if let Some(&layer) = self.exploded_view.compaction.region_layers.get(idx) {
                            region.exploded_layer = layer;
                        }
                    }
                }
                exploded_layer_table = self.exploded_view.compaction.prim_layers.clone();
                exploded_layer_table.truncate(self.collector.primitives.len());
                exploded_canvas_layers = self.exploded_view.compaction.canvas_prim_layers.clone();
                exploded_canvas_layers.truncate(self.collector.canvas_primitives.len());
                let popup_layer = self.exploded_view.compaction.popup_layer;
                let compacted_layer_count = self.exploded_view.compaction.layer_count;
                let max_compacted_layer = self
                    .exploded_view
                    .compaction
                    .active_layers
                    .last()
                    .copied()
                    .unwrap_or(0);

                let is_exiting = matches!(
                    self.exploded_view.phase,
                    crate::exploded_view::ExplodedPhase::Exiting
                );
                let need_adaptive_spacing = !is_exiting
                    && compacted_layer_count > 0
                    && !self.exploded_view.user_custom_z_spacing
                    && (self.exploded_view.needs_initial_adaptive_spacing
                        || (compacted_layer_count > 1
                            && self.exploded_view.camera.z_spacing <= 0.0
                            && self.exploded_view.transition.is_none()));
                if need_adaptive_spacing {
                    let adaptive = unbound_input::ExplodedCamera::adaptive_z_spacing(usize::from(
                        compacted_layer_count,
                    ));
                    if let Some(tr) = self.exploded_view.transition.as_mut() {
                        if !tr.exiting {
                            tr.to.z_spacing = adaptive;
                        }
                    } else {
                        self.exploded_view.camera.set_z_spacing(adaptive);
                    }
                    self.exploded_view.needs_initial_adaptive_spacing = false;
                }
                if self.exploded_view.needs_initial_fit
                    && !self.exploded_view.user_adjusted_camera
                    && !is_exiting
                    && host_content_vp.size.x > 1.0
                    && host_content_vp.size.y > 1.0
                {
                    if let Some(tr) = self.exploded_view.transition {
                        if !tr.exiting {
                            let fitted = self.exploded_view.compute_fitted_snapshot(
                                tr.to,
                                host_content_vp.size,
                                max_compacted_layer,
                            );
                            if let Some(tr_mut) = self.exploded_view.transition.as_mut() {
                                tr_mut.to = fitted;
                            }
                        }
                    } else {
                        let max_z = f32::from(max_compacted_layer)
                            * self.exploded_view.camera.z_spacing.max(0.0);
                        self.exploded_view.camera.fit_to_stack(
                            host_content_vp.size,
                            max_z,
                            crate::exploded_view::EXPLODED_FIT_HUD_TOP_PX,
                            crate::exploded_view::EXPLODED_FIT_HUD_BOTTOM_PX,
                            crate::exploded_view::EXPLODED_FIT_MARGIN_RATIO,
                        );
                    }
                    self.exploded_view.needs_initial_fit = false;
                }

                if !self.active_native_popups.is_empty() {
                    let scale = self.ctx.effective_scale().max(1e-3);
                    let popup_rects: Vec<Rect> = self
                        .active_native_popups
                        .values()
                        .map(|cfg| {
                            Rect::new(
                                host_offset.x + cfg.screen_rect.x as f32 / scale,
                                host_offset.y + cfg.screen_rect.y as f32 / scale,
                                cfg.screen_rect.width as f32 / scale,
                                cfg.screen_rect.height as f32 / scale,
                            )
                        })
                        .collect();
                    if let Some(pal) = exploded_palette.as_ref() {
                        let (p_prims, p_layers) =
                            crate::exploded_view::build_native_popup_placeholder_primitives(
                                &popup_rects,
                                popup_layer,
                                pal,
                            );
                        self.collector.primitives.extend(p_prims);
                        exploded_layer_table.extend(p_layers);
                    }
                }

                if self.exploded_view.pending_freeze_capture {
                    let mut frozen_prims = self.collector.canvas_primitives.clone();
                    frozen_prims.extend_from_slice(&self.collector.primitives);
                    let mut frozen_layers = exploded_canvas_layers.clone();
                    frozen_layers.extend_from_slice(&exploded_layer_table);
                    self.exploded_view.frozen_frame =
                        Some(crate::exploded_view::FrozenExplodedFrame {
                            host_primitives: frozen_prims,
                            host_payloads: self.collector.payloads.clone(),
                            host_transforms: self.collector.transforms.clone(),
                            host_clips: self.collector.clips.clone(),
                            host_backdrops: self.backdrops.clone(),
                            host_regions: regions.clone(),
                            layer_table: frozen_layers,
                            active_layers: self.exploded_view.compaction.active_layers.clone(),
                            zband_boundary_layers: self
                                .exploded_view
                                .compaction
                                .zband_boundary_layers
                                .clone(),
                            layer_count: self.exploded_view.compaction.layer_count,
                            popup_layer: self.exploded_view.compaction.popup_layer,
                            node_layers: self.exploded_view.compaction.node_layers.clone(),
                            node_has_visible_prims: self
                                .exploded_view
                                .compaction
                                .node_has_visible_prims
                                .clone(),
                            devtools_snapshot: None,
                        });
                    self.exploded_view.pending_freeze_capture = false;
                }
            }
            exploded_3d_end_before_canvas = self.collector.primitives.len();
        } else {
            self.exploded_view.last_gpu_config = None;
        }

        self.inspector.devtools_mut().exploded_view_active = exploded_active;
        let inspector_active = self.inspector.enabled() || self.debug_sanitizers;
        if inspector_active {
            self.inspector.tick(dt);
            let docked = self.inspector.devtools().dock.is_docked();
            let window_pointer = self.ctx.pointer + host_offset;
            let pointer_in_devtools_panel = self.inspector.enabled()
                && docked
                && self
                    .devtools_layout()
                    .panel_rect
                    .contains_point(window_pointer);
            let needs_element_tree = {
                let dt = self.inspector.devtools();
                self.debug_sanitizers
                    || dt.pick_mode.is_active()
                    || dt.show_layout_bounds
                    || dt.show_hit_regions
                    || matches!(
                        dt.active_panel,
                        unbound_devtools::DevToolsPanel::Elements
                            | unbound_devtools::DevToolsPanel::Console
                    )
            };
            let screen_geometry =
                if needs_element_tree || self.inspector.devtools().pick_mode.is_active() {
                    let scroll_offsets = self.collect_scroll_offsets();
                    inspector::NodeScreenGeometry::compute(&self.world, &scroll_offsets)
                } else {
                    inspector::NodeScreenGeometry::default()
                };
            if !pointer_in_devtools_panel && self.inspector.devtools().pick_mode.is_element() {
                self.inspector.update(
                    &self.world,
                    &regions,
                    window_pointer,
                    host_offset,
                    &screen_geometry,
                );
            } else {
                let _ = self.inspector.clear_pick();
            }
            if self.debug_sanitizers {
                let frame = inspector::capture_frame(&self.world, self.ctx.viewport);
                let report = unbound_headless::Harness::run(&frame);
                self.inspector.set_diagnostics(&report.diagnostics);
            } else {
                self.inspector.clear_diagnostics();
            }
            if self.inspector.enabled() {
                let next_locale = self.ctx.locale();
                let dt_state = self.inspector.devtools_mut();
                if dt_state.locale != next_locale {
                    dt_state.locale = next_locale;
                    dt_state.refresh_context_menu_labels();
                }
                let theme_set = unbound_theme::ThemeSet::for_product_with_system_accent(
                    self.ctx.preset,
                    self.ctx.accent,
                    self.ctx.resolved_system_accent(),
                );
                let theme_lut =
                    unbound_theme::ThemeLut::from_palette(theme_set.palette(self.ctx.theme));
                let mut snapshot = {
                    let i18n = self.ctx.i18n();
                    self.inspector.build_snapshot_with_tree(
                        &self.world,
                        &self.collector.semantics,
                        &self.collector,
                        &theme_lut,
                        self.performance.snapshot(),
                        Some(&self.performance),
                        &self.last_layout_stats,
                        self.full_viewport,
                        &i18n,
                        &screen_geometry,
                        needs_element_tree,
                    )
                };
                self.populate_frame_snapshot(&mut snapshot);
                if exploded_active {
                    self.exploded_view.fill_layer_names(&snapshot);
                }
                let hit_region_count = if needs_element_tree {
                    let host_hit_rects: Vec<Rect> = regions
                        .iter()
                        .filter(|r| {
                            r.layer != unbound_input::DEBUG_LAYER
                                && !unbound_devtools::is_devtools_key(r.node)
                                && r.bounds.size.x > 0.0
                                && r.bounds.size.y > 0.0
                        })
                        .map(|r| r.bounds)
                        .collect();
                    let count = host_hit_rects.len();
                    snapshot.hit_region_rects = host_hit_rects;
                    count
                } else {
                    regions
                        .iter()
                        .filter(|r| {
                            r.layer != unbound_input::DEBUG_LAYER
                                && !unbound_devtools::is_devtools_key(r.node)
                                && r.bounds.size.x > 0.0
                                && r.bounds.size.y > 0.0
                        })
                        .count()
                };

                if host_offset.x.abs() > 1e-4 || host_offset.y.abs() > 1e-4 {
                    for node in &mut snapshot.nodes {
                        node.world_rect = node.world_rect.translate(host_offset);
                        if let Some(clip) = node.clip_rect.as_mut()
                            && !clip.is_empty()
                        {
                            *clip = clip.translate(host_offset);
                        }
                    }
                    if let Some(sel) = snapshot.selected.as_mut() {
                        sel.box_model.margin_rect =
                            sel.box_model.margin_rect.translate(host_offset);
                        sel.box_model.border_rect =
                            sel.box_model.border_rect.translate(host_offset);
                        sel.box_model.padding_rect =
                            sel.box_model.padding_rect.translate(host_offset);
                        sel.box_model.content_rect =
                            sel.box_model.content_rect.translate(host_offset);
                        if let Some(clip) = sel.clip_rect.as_mut()
                            && !clip.is_empty()
                        {
                            *clip = clip.translate(host_offset);
                        }
                    }
                    for v in &mut snapshot.violations {
                        v.rect = v.rect.translate(host_offset);
                    }
                    if let Some(fc) = snapshot.frame_capture.as_mut() {
                        for prim in &mut fc.primitives {
                            prim.bounds[0] += host_offset.x;
                            prim.bounds[1] += host_offset.y;
                        }
                    }
                }

                let perf_snap = self.performance.snapshot();
                let render_us = (perf_snap.cpu.render_ms.max(0.0) * 1000.0) as u64;
                {
                    let dt_mut = self.inspector.devtools_mut();
                    if needs_element_tree {
                        dt_mut.sync_default_roots(&snapshot.nodes);
                        dt_mut.sync_search_matches(&snapshot);
                    }
                    dt_mut.sync_perf_from_snapshot(
                        perf_snap,
                        self.last_layout_stats.total_us(),
                        render_us,
                        hit_region_count,
                        self.host_glyph_count as usize,
                    );
                }

                let scale = self.ctx.effective_scale();
                let mut text_ctx = unbound_widgets::TextCtx {
                    engine: &mut self.text_engine,
                    cache: &mut self.glyph_cache,
                    atlas_clock: self.frame_count,
                    raster_scale: scale,
                    caret_blink_visible: true,
                };

                if exploded_active {
                    let node_layers = self.exploded_view.active_node_layers();
                    for node in &mut snapshot.nodes {
                        if let Some(world_id) =
                            crate::exploded_host::find_world_node_by_key_in_world(
                                &self.world,
                                node.key,
                            )
                        {
                            if let Some(&(layer, z_band)) = node_layers.get(&world_id) {
                                node.exploded_layer = layer;
                                node.z_band = z_band;
                            }
                        }
                    }
                    if let Some(sel) = snapshot.selected.as_mut() {
                        if let Some(matched) = snapshot.nodes.iter().find(|n| n.key == sel.key) {
                            sel.exploded_layer = matched.exploded_layer;
                            sel.z_band = matched.z_band;
                        }
                    }
                    snapshot.hovered_node_key = self.exploded_view.hovered_3d_node_key;

                    let find_host_region = |target_key: u64, preferred_layer: Option<u16>| {
                        regions
                            .iter()
                            .filter(|r| {
                                r.layer != unbound_input::DEBUG_LAYER
                                    && !unbound_devtools::is_devtools_key(r.node)
                                    && r.node == target_key
                                    && r.bounds.size.x > 0.0
                                    && r.bounds.size.y > 0.0
                            })
                            .max_by_key(|r| {
                                (
                                    preferred_layer.is_some_and(|l| r.exploded_layer == l),
                                    r.exploded_layer,
                                    r.z,
                                )
                            })
                    };
                    if let Some(hov_key) = snapshot.hovered_node_key {
                        if !snapshot.nodes.iter().any(|n| n.key == hov_key) {
                            if let Some(region) =
                                find_host_region(hov_key, self.exploded_view.hovered_3d_layer)
                            {
                                let z16 = u16::try_from(region.z).unwrap_or(u16::MAX);
                                let layer = self
                                    .exploded_view
                                    .hovered_3d_layer
                                    .unwrap_or(region.exploded_layer);
                                snapshot.nodes.push(unbound_devtools::DevToolsNodeItem {
                                    key: hov_key,
                                    parent_key: None,
                                    depth: 0,
                                    has_children: false,
                                    tag: "HitRegion".to_string(),
                                    label: format!("#{hov_key}"),
                                    semantic_id: None,
                                    display_name: None,
                                    tree_path: format!("HitRegion#{hov_key}"),
                                    world_rect: region.bounds,
                                    clip_rect: region.clip.map(|c| c.rect),
                                    primitive_count: 0,
                                    has_violation: false,
                                    is_hidden: false,
                                    is_portal: false,
                                    exploded_layer: layer,
                                    z_band: unbound_devtools::ExplodedZBand::from_z(z16),
                                });
                            }
                        }
                    }
                    if snapshot.selected.is_none() {
                        if let Some(sel_key) = self.inspector.devtools().selected_key {
                            if let Some(region) = find_host_region(sel_key, None) {
                                let z16 = u16::try_from(region.z).unwrap_or(u16::MAX);
                                let z_band = unbound_devtools::ExplodedZBand::from_z(z16);
                                let box_model = unbound_devtools::BoxModelMetrics::from_border_rect(
                                    region.bounds,
                                    [0.0; 4],
                                    [0.0; 4],
                                    [0.0; 4],
                                );
                                snapshot.selected =
                                    Some(unbound_devtools::DevToolsSelectedDetail {
                                        key: sel_key,
                                        tag: "HitRegion".to_string(),
                                        label: format!("#{sel_key}"),
                                        semantic_id: None,
                                        i18n_key: None,
                                        display_name: None,
                                        tree_path: format!("HitRegion#{sel_key}"),
                                        source_loc: String::new(),
                                        box_model,
                                        clip_rect: region.clip.map(|c| c.rect),
                                        style_groups: Vec::new(),
                                        a11y: None,
                                        missing_a11y_reason: None,
                                        primitive_count: 0,
                                        exploded_layer: region.exploded_layer,
                                        z_band,
                                    });
                                if !snapshot.nodes.iter().any(|n| n.key == sel_key) {
                                    snapshot.nodes.push(unbound_devtools::DevToolsNodeItem {
                                        key: sel_key,
                                        parent_key: None,
                                        depth: 0,
                                        has_children: false,
                                        tag: "HitRegion".to_string(),
                                        label: format!("#{sel_key}"),
                                        semantic_id: None,
                                        display_name: None,
                                        tree_path: format!("HitRegion#{sel_key}"),
                                        world_rect: region.bounds,
                                        clip_rect: region.clip.map(|c| c.rect),
                                        primitive_count: 0,
                                        has_violation: false,
                                        is_hidden: false,
                                        is_portal: false,
                                        exploded_layer: region.exploded_layer,
                                        z_band,
                                    });
                                }
                            }
                        }
                    }
                }

                if self.inspector.is_frame_highlight_exclusive() {
                    let highlight_out = self
                        .inspector
                        .emit_frame_highlight_overlay_with_surface_context(
                            &snapshot,
                            host_offset,
                            scale,
                            self.ctx.surface_context().with_supports_backdrop(false),
                        );
                    let hl_payload_base = self.collector.payloads.len() as u32;
                    self.collector.payloads.extend(highlight_out.payloads);
                    for mut prim in highlight_out.primitives {
                        if hl_payload_base != 0
                            && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
                        {
                            prim.extra_payload_idx =
                                prim.extra_payload_idx.saturating_add(hl_payload_base);
                        }
                        self.collector.primitives.push(prim);
                    }
                } else if exploded_active {
                    let projection = unbound_devtools::ExplodedHighlightProjection {
                        view_proj: self
                            .exploded_view
                            .camera
                            .view_proj_matrix(host_content_vp.size),
                        host_content_vp,
                        z_spacing: self.exploded_view.camera.z_spacing,
                        z_epsilon: unbound_devtools::ExplodedHighlightProjection::DEFAULT_Z_EPSILON,
                    };
                    let split_hl =
                        unbound_devtools::emit_devtools_exploded_highlight_overlay_with_text_ctx(
                            &snapshot,
                            self.inspector.devtools(),
                            &projection,
                            &mut text_ctx,
                        );
                    let world_hl_payload_base = self.collector.payloads.len() as u32;
                    self.collector
                        .payloads
                        .extend(split_hl.world_space_highlights.output.payloads);
                    for (idx, mut prim) in split_hl
                        .world_space_highlights
                        .output
                        .primitives
                        .into_iter()
                        .enumerate()
                    {
                        if world_hl_payload_base != 0
                            && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
                        {
                            prim.extra_payload_idx =
                                prim.extra_payload_idx.saturating_add(world_hl_payload_base);
                        }
                        self.collector.primitives.push(prim);
                        let layer = split_hl
                            .world_space_highlights
                            .prim_layers
                            .get(idx)
                            .copied()
                            .unwrap_or(0);
                        exploded_layer_table.push(unbound_gpu::pack_exploded_layer_entry(layer, 0));
                    }
                    exploded_3d_end_before_canvas = self.collector.primitives.len();

                    let label_payload_base = self.collector.payloads.len() as u32;
                    self.collector
                        .payloads
                        .extend(split_hl.screen_space_labels.payloads);
                    for mut prim in split_hl.screen_space_labels.primitives {
                        if label_payload_base != 0
                            && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
                        {
                            prim.extra_payload_idx =
                                prim.extra_payload_idx.saturating_add(label_payload_base);
                        }
                        self.collector.primitives.push(prim);
                    }
                } else {
                    let highlight_out =
                        unbound_devtools::emit_devtools_highlight_overlay_with_text_ctx(
                            &snapshot,
                            self.inspector.devtools(),
                            &mut text_ctx,
                        );
                    let hl_clip_base = u32::try_from(self.collector.clips.len())
                        .unwrap_or(unbound_gpu::data::CLIP_NONE.saturating_sub(1));
                    self.collector.clips.extend(highlight_out.clips);
                    let hl_payload_base = self.collector.payloads.len() as u32;
                    self.collector.payloads.extend(highlight_out.payloads);
                    for mut prim in highlight_out.primitives {
                        if hl_clip_base != 0 && prim.clip_idx != unbound_gpu::data::CLIP_NONE {
                            prim.clip_idx = prim.clip_idx.saturating_add(hl_clip_base);
                        }
                        if hl_payload_base != 0
                            && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
                        {
                            prim.extra_payload_idx =
                                prim.extra_payload_idx.saturating_add(hl_payload_base);
                        }
                        self.collector.primitives.push(prim);
                    }
                }

                self.pending_docked_vram_preview = None;
                self.pending_docked_preview_slots = [None, None];
                if docked {
                    crate::crash::GLOBAL_FLIGHT_RECORDER
                        .set_phase(crate::crash::FlightFramePhase::DevTools);
                    self.inspector
                        .devtools_mut()
                        .prepare_trees_for_frame(&snapshot);
                    let mut panel_out = unbound_devtools::emit_devtools_panel_with_text_ctx(
                        &snapshot,
                        self.inspector.devtools(),
                        &mut text_ctx,
                        self.ctx.surface_context().with_supports_backdrop(false),
                    );
                    resolve_widget_output_icons(
                        &mut panel_out.output,
                        &mut self.icon_atlas,
                        &mut text_ctx,
                        &mut self.collector.transforms,
                        None,
                        scale,
                        self.ctx.theme == ThemeKind::HighContrast,
                    );
                    let merged = crate::devtools_host::merge_devtools_panel_output(
                        panel_out,
                        &mut self.collector.primitives,
                        &mut self.collector.payloads,
                        &mut self.collector.clips,
                        &mut regions,
                        &mut self.collector.inspector_params,
                        &mut self.collector.focus_tree,
                        &mut self.focus,
                    );
                    crate::devtools_host::attach_frame_preview_inspector_params(
                        self.inspector.devtools(),
                        &merged.preview_slots,
                        &merged.preview_primitive_indices,
                        &self.collector.primitives,
                        &mut self.collector.payloads,
                        &mut self.collector.inspector_params,
                    );
                    self.devtools_docked_focused_rect = merged.focused_rect;
                    self.sync_focus_context();
                    self.sync_devtools_focus_mirrors();
                    if let (Some(abs_idx), Some(binding)) = (
                        merged.vram_preview_primitive_index,
                        merged.vram_preview_binding,
                    ) {
                        self.pending_docked_vram_preview = Some((abs_idx, binding));
                    }
                    for slot_idx in 0..2 {
                        if let (Some(abs_idx), Some(binding)) = (
                            merged.preview_primitive_indices[slot_idx],
                            merged.preview_slots[slot_idx].clone(),
                        ) {
                            self.pending_docked_preview_slots[slot_idx] = Some((abs_idx, binding));
                        }
                    }

                    self.inspector.set_last_frame_state(
                        snapshot,
                        merged.layout,
                        merged.tree_content_height,
                        merged.detail_content_height,
                    );
                    self.inspector.set_last_frame_metrics(
                        merged.frame_layout,
                        merged.frame_events_content_height,
                        merged.frame_inspector_content_height,
                    );
                    self.inspector.set_last_scroll_areas(merged.scroll_areas);
                    self.inspector.sync_emitted_panel_state(
                        merged.selectable_spans,
                        merged.context_menu_rect,
                        merged.context_menu_item_rects,
                        merged.context_submenu_rect,
                        merged.context_submenu_item_rects,
                    );
                    self.inspector.devtools_mut().decay_copy_feedback_on_frame();
                } else {
                    let prev_layout = self.inspector.last_panel_layout().unwrap_or_default();
                    let prev_tree_h = self.inspector.last_tree_content_height();
                    let prev_detail_h = self.inspector.last_detail_content_height();
                    self.inspector.set_last_frame_state(
                        snapshot,
                        prev_layout,
                        prev_tree_h,
                        prev_detail_h,
                    );
                }
            }
        }

        if exploded_active {
            let hud_scale = self.ctx.effective_scale();
            self.emit_exploded_hud_overlay(host_content_vp, &mut regions, hud_scale);
        }

        if self.performance.managed_overlay && self.performance.is_overlay_visible() {
            let viewport_rect = Rect::new(
                host_content_vp.origin.x,
                host_content_vp.origin.y,
                host_content_vp.size.x,
                host_content_vp.size.y,
            );
            let safe_insets = self.perf_monitor_safe_insets();
            let overlay_rect = self
                .performance
                .effective_overlay_rect(viewport_rect, safe_insets);
            let is_dragging = self.performance.is_dragging();
            let (hovered_key, pressed_key) = if self.performance.click_through {
                (None, None)
            } else {
                let hovered = self
                    .router
                    .hover()
                    .filter(|&k| is_perf_monitor_key(k))
                    .or(self.performance.last_hover_key);
                let pressed = self
                    .router
                    .pointer()
                    .pressed()
                    .filter(|&k| is_perf_monitor_key(k));
                (hovered, pressed)
            };
            let phase = if is_dragging || pressed_key.is_some() {
                unbound_widgets::PointerPhase::Pressed
            } else if hovered_key.is_some() {
                unbound_widgets::PointerPhase::Hovered
            } else {
                unbound_widgets::PointerPhase::Idle
            };
            let control = ControlState {
                phase,
                ..ControlState::default()
            };
            let mut desc = PerformanceMonitorDesc::floating(
                viewport_rect,
                self.performance.monitor_state.corner,
                self.performance.monitor_state.mode,
                self.performance.snapshot().clone(),
            )
            .with_rect(overlay_rect)
            .with_metric(self.performance.monitor_state.metric)
            .with_paused(self.performance.monitor_state.paused)
            .with_click_through(self.performance.click_through)
            .with_pointer_states(hovered_key, pressed_key);
            if self.ctx.theme == ThemeKind::HighContrast || is_dragging {
                desc = desc.with_acrylic(unbound_widgets::AcrylicPreset::Solid);
            }
            let scale = self.ctx.effective_scale();
            let mut text_ctx = unbound_widgets::TextCtx {
                engine: &mut self.text_engine,
                cache: &mut self.glyph_cache,
                atlas_clock: self.frame_count,
                raster_scale: scale,
                caret_blink_visible: true,
            };
            let mut out = unbound_widgets::emit_performance_monitor_with_shaper(
                MANAGED_PERF_MONITOR_KEY,
                &desc,
                control,
                |text, r, size, weight, align_x, align_y| {
                    text_ctx.shape_line(text, r, size, weight, align_x, align_y)
                },
            );
            resolve_widget_output_icons(
                &mut out,
                &mut self.icon_atlas,
                &mut text_ctx,
                &mut self.collector.transforms,
                None,
                scale,
                self.ctx.theme == ThemeKind::HighContrast,
            );
            let perf_focus_payload = crate::performance::build_perf_monitor_focus_payload(
                &out,
                self.performance.monitor_state.mode,
                self.performance.click_through,
            );
            self.managed_tooltip
                .registered_anchors
                .retain(|k, _| !is_perf_monitor_key(*k));
            self.performance.tooltip_anchors.clear();
            if !self.performance.click_through {
                for (anchor_key, a11y_node) in &out.sub_a11y {
                    if !a11y_node.label.is_empty() {
                        self.managed_tooltip
                            .registered_anchors
                            .insert(*anchor_key, unbound_widgets::TOOLTIP_DELAY_MS as u64);
                        self.performance.tooltip_anchors.push((
                            *anchor_key,
                            a11y_node.label.clone(),
                            a11y_node.bounds,
                        ));
                    }
                }
            } else if self
                .managed_tooltip
                .active_anchor
                .is_some_and(is_perf_monitor_key)
            {
                let now_ms = self.now_ms();
                let _ = self.managed_tooltip.hide(&mut self.timers, now_ms);
            }
            let mut surface_ctx = self.ctx.surface_context();
            if is_dragging {
                surface_ctx = surface_ctx.with_supports_backdrop(false);
            }
            for mut chrome in out.surfaces {
                if chrome.node == 0 {
                    chrome.node = MANAGED_PERF_MONITOR_KEY;
                }
                if is_dragging {
                    chrome = chrome.with_override(unbound_widgets::SurfaceOverride::Style(
                        unbound_theme::SurfaceStyle::Solid,
                    ));
                }
                let resolved = chrome.resolve(surface_ctx);
                if let Some(req) = resolved.backdrop {
                    self.collector.backdrops.push(req);
                }
                self.collector.primitives.extend(resolved.primitives);
            }
            let payload_base = self.collector.payloads.len() as u32;
            self.collector.payloads.extend(out.payloads);
            for mut prim in out.primitives {
                if payload_base != 0 && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
                {
                    prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
                }
                self.collector.primitives.push(prim);
            }
            if let Some(mut hit) = out.hit {
                hit.layer = unbound_input::DEBUG_LAYER;
                regions.push(hit);
            }
            for mut sub in out.sub_hits {
                sub.layer = unbound_input::DEBUG_LAYER;
                regions.push(sub);
            }
            if !self.performance.click_through {
                let _ = crate::devtools_input_host::replay_perf_monitor_focus_and_emit_adorner(
                    perf_focus_payload,
                    &mut self.collector.focus_tree,
                    &mut self.focus,
                    &mut self.collector.primitives,
                    &mut self.collector.clips,
                );
                self.sync_focus_context();
                let active_perf_tip = if self.ctx.window_focused && !is_dragging {
                    self.managed_tooltip.visible_anchor().and_then(|anchor| {
                        self.performance
                            .tooltip_anchor(anchor)
                            .map(|(text, rect)| (anchor, text.to_owned(), rect))
                    })
                } else {
                    None
                };
                if let Some((tip_anchor, tip_text, anchor_rect)) = active_perf_tip {
                    let tip_key = mix_key(tip_anchor, 0x4639_5449_5000);
                    let mut tip_text_ctx = unbound_widgets::TextCtx {
                        engine: &mut self.text_engine,
                        cache: &mut self.glyph_cache,
                        atlas_clock: self.frame_count,
                        raster_scale: scale,
                        caret_blink_visible: true,
                    };
                    let mut tip_desc = unbound_widgets::TooltipDesc::labeled(
                        anchor_rect,
                        viewport_rect,
                        &tip_text,
                    )
                    .measured_with_text_ctx(&mut tip_text_ctx);
                    tip_desc.z = unbound_abi::PERF_MONITOR_TOOLTIP_Z_BASE;
                    let (mut tip_out, _) = tip_desc.render_with_text_ctx(
                        tip_key,
                        tip_anchor,
                        ControlState::default(),
                        &mut tip_text_ctx,
                    );
                    tip_out.hit = None;
                    tip_out.sub_hits.clear();
                    tip_out.focusable = false;
                    tip_out.focus_emits.clear();
                    resolve_widget_output_icons(
                        &mut tip_out,
                        &mut self.icon_atlas,
                        &mut tip_text_ctx,
                        &mut self.collector.transforms,
                        None,
                        scale,
                        self.ctx.theme == ThemeKind::HighContrast,
                    );
                    let tip_surface_ctx = self.ctx.surface_context();
                    for mut chrome in tip_out.surfaces {
                        if chrome.node == 0 {
                            chrome.node = tip_key;
                        }
                        let resolved = chrome.resolve(tip_surface_ctx);
                        if let Some(req) = resolved.backdrop {
                            self.collector.backdrops.push(req);
                        }
                        self.collector.primitives.extend(resolved.primitives);
                    }
                    let tip_payload_base = self.collector.payloads.len() as u32;
                    self.collector.payloads.extend(tip_out.payloads);
                    for mut prim in tip_out.primitives {
                        if tip_payload_base != 0
                            && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
                        {
                            prim.extra_payload_idx =
                                prim.extra_payload_idx.saturating_add(tip_payload_base);
                        }
                        self.collector.primitives.push(prim);
                    }
                }
            } else {
                debug_assert!(perf_focus_payload.is_empty());
            }
        } else {
            self.performance.tooltip_anchors.clear();
            self.managed_tooltip
                .registered_anchors
                .retain(|k, _| !is_perf_monitor_key(*k));
            if self
                .managed_tooltip
                .active_anchor
                .is_some_and(is_perf_monitor_key)
            {
                let now_ms = self.now_ms();
                let _ = self.managed_tooltip.hide(&mut self.timers, now_ms);
            }
        }

        if exploded_active {
            let resolver = self.exploded_view.build_raycast_resolver(host_content_vp);
            self.router.set_exploded_resolver(Some(resolver));
        } else if self.router.exploded_resolver().is_some() {
            self.router.set_exploded_resolver(None);
        }
        let skip_hit_router = !self.last_frame_ran_layout
            && !self.force_rebuild
            && !inspector_active
            && !exploded_active
            && regions.as_slice() == self.router.regions();
        if skip_hit_router {
            self.hit_router_skipped_frames = self.hit_router_skipped_frames.saturating_add(1);
        } else {
            self.router.set_regions(regions);
        }
        self.sync_router_context();
        self.sync_focus_context();
        self.sync_overlay_context();
        self.sync_mounted_widgets_context();
        self.sync_layout_parents_context();

        let overlay_audit = crate::testing::audit_overlay_stack(self);
        #[cfg(debug_assertions)]
        if !overlay_audit.is_clean() {
            for violation in overlay_audit.violations() {
                tracing::warn!(
                    target: "unbound_app::overlay_audit",
                    kind = ?violation.kind,
                    overlay_key = violation.overlay_key,
                    node_key = violation.node_key,
                    detail = %violation.detail,
                    "overlay stack frame invariant violation"
                );
            }
        }
        self.last_overlay_audit = overlay_audit;

        let upload_prep_started = Instant::now();
        let canvas_count = self.collector.finalize_canvas_layer() as usize;
        self.host_primitive_count = host_ui_primitive_count.saturating_add(canvas_count);
        if exploded_active {
            let mut full_layer_table =
                Vec::with_capacity(canvas_count + exploded_layer_table.len());
            if canvas_count > 0 {
                if exploded_canvas_layers.len() >= canvas_count {
                    full_layer_table.extend_from_slice(&exploded_canvas_layers[..canvas_count]);
                } else {
                    full_layer_table.extend_from_slice(&exploded_canvas_layers);
                    let pad = exploded_canvas_layers.last().copied().unwrap_or(0);
                    full_layer_table.resize(canvas_count, pad);
                }
            }
            full_layer_table.extend_from_slice(&exploded_layer_table);
            self.exploded_view
                .apply_layer_visibility(&mut full_layer_table);
            let seg3d_count =
                u32::try_from(exploded_3d_end_before_canvas.saturating_add(canvas_count))
                    .unwrap_or(u32::MAX);
            if let Some(pal) = exploded_palette.as_ref() {
                self.exploded_view.last_gpu_config = Some(self.exploded_view.build_gpu_config(
                    host_content_vp,
                    self.full_viewport,
                    host_offset,
                    seg3d_count,
                    full_layer_table,
                    pal,
                ));
            }
        }
        if canvas_count > 0 {
            for (idx, _, _) in &mut self.last_blur_primitive_targets {
                *idx += canvas_count;
            }
            for slot in &mut self.retained_anim_slots {
                slot.prim_range.0 = slot.prim_range.0.saturating_add(canvas_count);
                slot.prim_range.1 = slot.prim_range.1.saturating_add(canvas_count);
            }
        }
        let transforms_changed = self.collector.transforms != self.previous_transforms;
        let clips_changed = self.collector.clips != self.previous_clips;
        let structure_changed = clips_changed;
        let inspector_params_changed =
            self.collector.inspector_params != self.previous_inspector_params;
        let compare_diff_params_changed =
            self.compare_diff_params != self.previous_compare_diff_params;
        let aux_changed = self.collector.payloads != self.previous_payloads
            || transforms_changed
            || inspector_params_changed
            || compare_diff_params_changed;
        let phys_vp = self.ctx.physical_viewport();
        let phys_w = phys_vp.x.max(1.0).round() as u32;
        let phys_h = phys_vp.y.max(1.0).round() as u32;
        let diff_with_damage = diff_primitives_with_damage(
            &self.previous_primitives,
            &self.collector.primitives,
            &self.previous_payloads,
            &self.collector.payloads,
            &self.previous_transforms,
            &self.collector.transforms,
            &self.collector.clips,
            structure_changed || self.force_rebuild,
            self.ctx.effective_scale(),
            phys_w,
            phys_h,
        );
        let diff = diff_with_damage.diff;
        let dirty_in_place = self.asset_hub.take_dirty_in_place_external_handles();
        let mut damage_rect = if inspector_params_changed || compare_diff_params_changed {
            None
        } else {
            diff_with_damage.damage
        };
        if !dirty_in_place.is_empty()
            && let Some(ref mut acc_damage) = damage_rect
        {
            let scale = self.ctx.effective_scale();
            for handle in dirty_in_place {
                if let Some((slot, _, _)) = self.asset_hub.external_texture_slot(handle) {
                    for prim in &self.collector.primitives {
                        if (prim.prim_type_and_flags & 0xFF) == unbound_gpu::PrimType::Image as u32
                            && (prim.border_token_or_tex == slot
                                || self
                                    .collector
                                    .payloads
                                    .get(prim.extra_payload_idx as usize)
                                    .and_then(GpuPayload::image_compare_diff_idx)
                                    .and_then(|idx| self.compare_diff_params.get(idx as usize))
                                    .is_some_and(|p| p.second_texture_slot == slot))
                        {
                            let rect = primitive_screen_damage_rect(
                                prim,
                                &self.collector.transforms,
                                scale,
                                phys_w,
                                phys_h,
                            );
                            *acc_damage = acc_damage.union(rect);
                        }
                    }
                }
            }
        }
        let cpu_redraw_tier =
            if !self.last_frame_ran_layout && !self.force_rebuild && !dirty.needs_rebuild() {
                self.tier1_zero_layout_frames = self.tier1_zero_layout_frames.saturating_add(1);
                CpuRedrawTier::Tier1ZeroLayout
            } else {
                CpuRedrawTier::FullRebuild
            };
        let bytes = diff.bytes(self.collector.primitives.len());

        self.previous_primitives.clear();
        self.previous_primitives
            .extend_from_slice(&self.collector.primitives);
        self.previous_payloads.clear();
        self.previous_payloads
            .extend_from_slice(&self.collector.payloads);
        self.previous_inspector_params.clear();
        self.previous_inspector_params
            .extend_from_slice(&self.collector.inspector_params);
        self.previous_compare_diff_params.clear();
        self.previous_compare_diff_params
            .extend_from_slice(&self.compare_diff_params);
        self.previous_transforms.clear();
        self.previous_transforms
            .extend_from_slice(&self.collector.transforms);
        self.previous_clips.clear();
        self.previous_clips.extend_from_slice(&self.collector.clips);
        let upload_prep_ms = upload_prep_started.elapsed().as_secs_f32() * 1000.0;
        self.last_frame_cpu_timing.view_ms = view_elapsed_ms;
        self.last_frame_cpu_timing.layout_ms = layout_elapsed_ms;
        self.last_frame_cpu_timing.upload_ms = upload_prep_ms;

        self.diff = diff.clone();
        self.backdrops.clear();
        self.backdrops.extend_from_slice(&self.collector.backdrops);
        self.force_rebuild = false;
        if self.inspector.enabled() && self.inspector.devtools().dock.is_docked() {
            let dt_state = self.inspector.devtools();
            let has_toast_ttl = dt_state.copy_feedback.is_some()
                || matches!(
                    dt_state.vram.export_state,
                    unbound_devtools::VramExportState::Completed { .. }
                        | unbound_devtools::VramExportState::Failed { .. }
                );
            if has_toast_ttl {
                self.dirty = self.dirty.merge(DirtyFlags::PAINT);
            }
        }

        let video_surface_ops = self.asset_hub.drain_video_surface_ops(self.frame_count);
        let video_metrics = self.asset_hub.video_surface_metrics();
        let custom_viewports = self.custom_viewport_last_entries.clone();
        let active_custom_viewports = custom_viewports.len();
        let viewport_pass_dispatches =
            core::mem::take(&mut self.custom_viewport_pending_dispatches);
        let viewport_resize_count = core::mem::take(&mut self.custom_viewport_frame_resize_count);
        if viewport_resize_count > 0 || viewport_pass_dispatches > 0 {
            self.active_preview_custom_viewport_epoch =
                self.active_preview_custom_viewport_epoch.wrapping_add(1);
        }
        if self.asset_hub.finish_bc7_frame_lru() {
            self.dirty = self.dirty.merge(DirtyFlags::PAINT);
            self.only_builtin_anim_dirty = false;
        }
        if self.scene_revision == 0 || !matches!(diff, SceneDiff::Identical) || aux_changed {
            self.scene_revision = self.scene_revision.wrapping_add(1).max(1);
        }
        self.last_damage_rect = damage_rect;
        self.last_cpu_redraw_tier = cpu_redraw_tier;

        let report = FrameReport {
            diff,
            damage_rect,
            cpu_redraw_tier,
            dirty,
            primitives: self.collector.primitives.len(),
            bytes,
            aux_changed,
            backdrops: self.backdrops.clone(),
            atlas_uploads: self.collect_atlas_uploads(),
            external_texture_ops: self.take_external_texture_ops_merged(),
            managed_external_texture_ops: self.take_managed_external_texture_ops_merged(),
            video_surface_ops,
            texture_blurs: self.last_texture_blurs.clone(),
            video_frame_upload_count: video_metrics.frame_upload_count,
            video_frame_dropped_count: video_metrics.frame_dropped_count,
            active_video_surfaces: video_metrics.active_surfaces,
            video_vram_bytes: video_metrics.vram_bytes,
            video_eviction_count: video_metrics.eviction_count,
            video_upload_tier: video_metrics.upload_tier,
            custom_viewports,
            active_custom_viewports,
            viewport_pass_dispatches,
            viewport_resize_count,
            bc7_active_pages: self.asset_hub.bc7_active_pages(),
            bc7_vram_bytes: self.asset_hub.bc7_vram_bytes(),
            bc7_uploads_this_frame: self.asset_hub.bc7_uploads_this_frame(),
            bc7_pending_uploads: self.asset_hub.bc7_pending_uploads(),
            bc7_eviction_count: self.asset_hub.bc7_eviction_count(),
            bc7_fallback_active: self.asset_hub.bc7_fallback_active(),
            bc7_ops: self.take_bc7_ops_merged(),
            tile_atlas_ops: self.take_tile_atlas_ops_merged(),
        };
        self.apply_deferred_scene_sync(report)
    }

    fn try_tier2_direct_patch_frame(&mut self, dirty: DirtyFlags) -> Option<FrameReport> {
        let upload_prep_started = Instant::now();
        let scale = self.ctx.effective_scale();
        let high_contrast = self.ctx.theme == ThemeKind::HighContrast;
        let slots = self.retained_anim_slots.clone();
        let mut patched_ok = true;

        {
            let store = self.widget_state.borrow();
            for slot in &slots {
                let Some((_, widget)) = self.mounted_widgets.get(&slot.key) else {
                    patched_ok = false;
                    break;
                };
                let mut text_ctx = unbound_widgets::TextCtx {
                    engine: &mut self.text_engine,
                    cache: &mut self.glyph_cache,
                    atlas_clock: self.frame_count,
                    raster_scale: scale,
                    caret_blink_visible: true,
                };
                let raw_output = widget.emit_laid_out_erased(
                    slot.key,
                    slot.rect,
                    slot.control_state,
                    &store,
                    &mut text_ctx,
                );
                let mut output = layout_pending::apply_z_base(raw_output, slot.z_base);
                let transforms_len_before = self.collector.transforms.len();
                resolve_widget_output_icons(
                    &mut output,
                    &mut self.icon_atlas,
                    &mut text_ctx,
                    &mut self.collector.transforms,
                    Some((
                        slot.key,
                        &mut self.icon_motions,
                        None,
                        self.ctx.motion_policy,
                    )),
                    scale,
                    high_contrast,
                );
                if self.collector.transforms.len() != transforms_len_before
                    || !self.collector.patch_retained_slot(
                        slot.key,
                        slot.prim_range,
                        slot.payload_range,
                        slot.clip_idx,
                        slot.transform_idx,
                        slot.active_opacity,
                        slot.z_guard,
                        output,
                    )
                {
                    self.collector.transforms.truncate(transforms_len_before);
                    patched_ok = false;
                    break;
                }
            }
        }

        if !patched_ok {
            self.collector.primitives.clear();
            self.collector
                .primitives
                .extend_from_slice(&self.previous_primitives);
            self.collector.payloads.clear();
            self.collector
                .payloads
                .extend_from_slice(&self.previous_payloads);
            return None;
        }

        let aux_changed = self.collector.payloads != self.previous_payloads
            || self.collector.transforms != self.previous_transforms;
        let phys_vp = self.ctx.physical_viewport();
        let phys_w = phys_vp.x.max(1.0).round() as u32;
        let phys_h = phys_vp.y.max(1.0).round() as u32;
        let diff_with_damage = diff_primitives_with_damage(
            &self.previous_primitives,
            &self.collector.primitives,
            &self.previous_payloads,
            &self.collector.payloads,
            &self.previous_transforms,
            &self.collector.transforms,
            &self.collector.clips,
            false,
            scale,
            phys_w,
            phys_h,
        );
        let diff = diff_with_damage.diff;
        let damage_rect = diff_with_damage.damage;
        let bytes = diff.bytes(self.collector.primitives.len());

        for slot in &slots {
            self.previous_primitives[slot.prim_range.0..slot.prim_range.1]
                .copy_from_slice(&self.collector.primitives[slot.prim_range.0..slot.prim_range.1]);
            self.previous_payloads[slot.payload_range.0..slot.payload_range.1].copy_from_slice(
                &self.collector.payloads[slot.payload_range.0..slot.payload_range.1],
            );
        }

        let upload_prep_ms = upload_prep_started.elapsed().as_secs_f32() * 1000.0;
        self.last_frame_cpu_timing.view_ms = 0.0;
        self.last_frame_cpu_timing.layout_ms = 0.0;
        self.last_frame_cpu_timing.upload_ms = upload_prep_ms;
        self.last_layout_stats = LayoutStats::default();
        self.last_frame_ran_layout = false;

        self.diff = diff.clone();
        self.last_damage_rect = damage_rect;
        self.last_cpu_redraw_tier = CpuRedrawTier::Tier2DirectPatch;
        self.tier2_direct_patch_frames = self.tier2_direct_patch_frames.saturating_add(1);
        self.hit_router_skipped_frames = self.hit_router_skipped_frames.saturating_add(1);

        let video_surface_ops = self.asset_hub.drain_video_surface_ops(self.frame_count);
        let video_metrics = self.asset_hub.video_surface_metrics();
        let custom_viewports = self.custom_viewport_last_entries.clone();
        let active_custom_viewports = custom_viewports.len();
        let viewport_pass_dispatches =
            core::mem::take(&mut self.custom_viewport_pending_dispatches);
        let viewport_resize_count = core::mem::take(&mut self.custom_viewport_frame_resize_count);
        if viewport_resize_count > 0 || viewport_pass_dispatches > 0 {
            self.active_preview_custom_viewport_epoch =
                self.active_preview_custom_viewport_epoch.wrapping_add(1);
        }
        if self.asset_hub.finish_bc7_frame_lru() {
            self.dirty = self.dirty.merge(DirtyFlags::PAINT);
            self.only_builtin_anim_dirty = false;
        }
        if self.scene_revision == 0 || !matches!(diff, SceneDiff::Identical) || aux_changed {
            self.scene_revision = self.scene_revision.wrapping_add(1).max(1);
        }

        Some(FrameReport {
            diff,
            damage_rect,
            cpu_redraw_tier: CpuRedrawTier::Tier2DirectPatch,
            dirty,
            primitives: self.collector.primitives.len(),
            bytes,
            aux_changed,
            backdrops: self.backdrops.clone(),
            atlas_uploads: self.collect_atlas_uploads(),
            external_texture_ops: self.take_external_texture_ops_merged(),
            managed_external_texture_ops: self.take_managed_external_texture_ops_merged(),
            video_surface_ops,
            texture_blurs: self.last_texture_blurs.clone(),
            video_frame_upload_count: video_metrics.frame_upload_count,
            video_frame_dropped_count: video_metrics.frame_dropped_count,
            active_video_surfaces: video_metrics.active_surfaces,
            video_vram_bytes: video_metrics.vram_bytes,
            video_eviction_count: video_metrics.eviction_count,
            video_upload_tier: video_metrics.upload_tier,
            custom_viewports,
            active_custom_viewports,
            viewport_pass_dispatches,
            viewport_resize_count,
            bc7_active_pages: self.asset_hub.bc7_active_pages(),
            bc7_vram_bytes: self.asset_hub.bc7_vram_bytes(),
            bc7_uploads_this_frame: self.asset_hub.bc7_uploads_this_frame(),
            bc7_pending_uploads: self.asset_hub.bc7_pending_uploads(),
            bc7_eviction_count: self.asset_hub.bc7_eviction_count(),
            bc7_fallback_active: self.asset_hub.bc7_fallback_active(),
            bc7_ops: self.take_bc7_ops_merged(),
            tile_atlas_ops: self.take_tile_atlas_ops_merged(),
        })
    }

    #[must_use]
    pub fn asset_hub(&self) -> &AssetHub {
        &self.asset_hub
    }

    pub fn asset_hub_mut(&mut self) -> &mut AssetHub {
        &mut self.asset_hub
    }

    #[must_use]
    pub const fn gpu_device_luid(&self) -> Option<[u8; 8]> {
        self.asset_hub.gpu_device_luid()
    }

    #[must_use]
    pub fn world(&self) -> &UiWorld {
        &self.world
    }

    #[must_use]
    pub fn logical_viewports(&self) -> &[LogicalViewportArea] {
        &self.logical_viewports
    }

    #[must_use]
    pub fn export_persisted_ui_state(&self) -> PersistedUiStateSnapshot {
        let mut snapshot = self.scroll_persistence.export();
        let store = self.widget_state.borrow();
        snapshot.popup_sizes = store.popup_sizes().export_persisted();
        snapshot.reorder_layouts = store.reorder_layouts().export_persisted();
        snapshot.panel_stacks = store.panel_stacks().export_persisted();
        if !self.path_picker_persisted_history.is_empty()
            && let Ok(val) = serde_json::to_value(&self.path_picker_persisted_history)
        {
            snapshot
                .extensions
                .insert("path_picker_history".to_owned(), val);
        }
        snapshot
    }

    pub fn hydrate_persisted_ui_state(&mut self, snapshot: PersistedUiStateSnapshot) {
        let now_ms = self.now_ms();
        {
            let mut store = self.widget_state.borrow_mut();
            store
                .popup_sizes_mut()
                .hydrate_persisted(&snapshot.popup_sizes);
            store
                .reorder_layouts_mut()
                .hydrate_persisted(&snapshot.reorder_layouts);
            store
                .panel_stacks_mut()
                .hydrate_persisted(&snapshot.panel_stacks);
        }
        if let Some(raw) = snapshot.extensions.get("path_picker_history")
            && let Ok(history_map) = serde_json::from_value::<
                std::collections::BTreeMap<unbound_widgets::PersistKey, Vec<String>>,
            >(raw.clone())
        {
            self.path_picker_persisted_history = history_map;
        }
        self.scroll_persistence.hydrate(snapshot, now_ms);
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    #[must_use]
    pub fn is_panel_stack_persistent_dirty(&self) -> bool {
        self.widget_state
            .borrow()
            .panel_stacks()
            .is_persistent_dirty()
    }

    pub fn take_panel_stack_persistent_dirty(&mut self) -> bool {
        self.widget_state
            .borrow_mut()
            .panel_stacks_mut()
            .take_persistent_dirty()
    }

    #[must_use]
    pub fn panel_stack_persistent_revision(&self) -> u64 {
        self.widget_state
            .borrow()
            .panel_stacks()
            .persistent_revision()
    }

    pub fn take_panel_stack_host_menu_action(
        &mut self,
        stack_key: u64,
    ) -> Option<(String, String)> {
        self.widget_state
            .borrow_mut()
            .get_mut::<PanelStackRuntimeState>(stack_key)
            .and_then(|ps| ps.pending_host_menu_action.take())
    }

    pub(crate) fn cancel_active_panel_stack_drag(&mut self) -> bool {
        let active_keys: Vec<u64> = self.active_panel_stacks.borrow().clone();
        if active_keys.is_empty() {
            return false;
        }
        let mut any_cancelled = false;
        let mut was_dragging = false;
        {
            let mut store = self.widget_state.borrow_mut();
            let mut header_keys_to_clear = Vec::new();
            for stack_key in &active_keys {
                if let Some(ps) = store.get_mut::<PanelStackRuntimeState>(*stack_key) {
                    if unbound_widgets::is_panel_stack_dragging(&ps.state) {
                        was_dragging = true;
                    }
                    if ps.state.cancel_drag() {
                        any_cancelled = true;
                        header_keys_to_clear.extend(ps.header_main_keys.keys().copied());
                    }
                }
            }
            for hk in header_keys_to_clear {
                if let Some(hst) = store.get_mut::<unbound_widgets::PanelStackHeaderState>(hk) {
                    *hst = unbound_widgets::PanelStackHeaderState::default();
                }
            }
        }
        if was_dragging {
            let _ = self.cancel_item_reorder();
            self.clear_edge_autoscroll();
        }
        any_cancelled
    }

    #[inline]
    fn panel_stack_now_ms(&self) -> u64 {
        (self.time.max(0.0) * 1000.0).round() as u64
    }

    pub(crate) fn drain_panel_stack_header_action(&mut self, header_key: u64) -> DirtyFlags {
        let action = {
            let mut store = self.widget_state.borrow_mut();
            store
                .get_mut::<unbound_widgets::PanelStackHeaderState>(header_key)
                .and_then(unbound_widgets::PanelStackHeaderState::take_action)
        };
        let Some(action) = action else {
            return DirtyFlags::NONE;
        };
        let active_keys: Vec<u64> = self.active_panel_stacks.borrow().clone();
        if active_keys.is_empty() {
            return DirtyFlags::NONE;
        }
        match action {
            unbound_widgets::PanelStackHeaderAction::CancelDrag => {
                if self.cancel_active_panel_stack_drag() {
                    self.force_rebuild = true;
                    return DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
                return DirtyFlags::NONE;
            }
            unbound_widgets::PanelStackHeaderAction::OpenContextMenu(pos) => {
                let anchor = if pos == Vec2::ZERO {
                    self.widget_rect(header_key)
                        .map_or(pos, |r| Vec2::new(r.origin.x + 8.0, r.max().y))
                } else {
                    pos
                };
                if self.try_open_panel_stack_context_menu(header_key, anchor) {
                    return DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
                return DirtyFlags::NONE;
            }
            _ => {}
        }

        let policy = self.ctx.motion_policy;
        let mut anim_stack: Option<u64> = None;
        let mut changed = false;
        let mut keep_focus_header = false;
        {
            let mut store = self.widget_state.borrow_mut();
            let mut committed_sync: Option<(u64, UiStateScope, PersistedPanelStackState)> = None;
            for stack_key in active_keys {
                if let Some(ps) = store.get_mut::<PanelStackRuntimeState>(stack_key)
                    && let Some(panel_id) = ps.header_main_keys.get(&header_key).cloned()
                {
                    let items = ps.items.clone();
                    let allow_reorder = ps.allow_reorder;
                    let labels = ps.labels.clone();
                    match action {
                        unbound_widgets::PanelStackHeaderAction::Toggle => {
                            changed = ps.state.toggle_panel(&panel_id, &items);
                        }
                        unbound_widgets::PanelStackHeaderAction::SoloOrInvert => {
                            changed = ps.state.solo_or_invert_toggle(&panel_id, &items);
                        }
                        unbound_widgets::PanelStackHeaderAction::Reorder(dir) => {
                            changed = ps.state.reorder_keyboard(
                                &panel_id,
                                dir,
                                allow_reorder,
                                &items,
                                &labels,
                            );
                            if changed {
                                keep_focus_header = true;
                            }
                        }
                        unbound_widgets::PanelStackHeaderAction::CancelDrag
                        | unbound_widgets::PanelStackHeaderAction::OpenContextMenu(_) => {}
                    }
                    if changed {
                        let anim_out = ps.state.tick_with_policy(0.0, policy, &items);
                        if anim_out.keep_animating {
                            anim_stack = Some(stack_key);
                        }
                    }
                    if let Some((scope, snap)) = ps.take_dirty_persisted() {
                        committed_sync = Some((stack_key, scope, snap));
                    }
                    break;
                }
            }
            if let Some((sk, scope, snap)) = committed_sync {
                let _ = store.panel_stacks_mut().set(sk, &scope, snap);
            }
        }
        if let Some(sk) = anim_stack {
            let mut anims = self.active_content_animations.borrow_mut();
            if !anims.panel_stacks.contains(&sk) {
                anims.panel_stacks.push(sk);
            }
            anims.has_continuous = true;
        }
        if keep_focus_header {
            self.ctx.request_focus = Some((header_key, FocusCause::Programmatic));
        }
        if changed {
            self.force_rebuild = true;
            DirtyFlags::LAYOUT | DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    pub fn release_scope(&mut self, scope_id: u64) -> usize {
        let released = self.widget_state.borrow_mut().release_scope(scope_id);
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        released
    }

    #[must_use]
    pub const fn is_popup_resizing(&self) -> bool {
        self.popup_resize_session.is_dragging()
    }

    #[must_use]
    pub const fn is_popup_resizing_node(&self, popup_key: u64) -> bool {
        self.popup_resize_session.is_dragging_popup(popup_key)
    }

    #[must_use]
    pub const fn is_native_popup_sync_suppressed(&self) -> bool {
        self.popup_resize_session.suppresses_native_popup_sync()
    }

    pub fn reset_popup_size(
        &mut self,
        popup_key: u64,
        spec: &ResizableSpec,
    ) -> Option<PopupResizeReset> {
        let reset = {
            let mut store = self.widget_state.borrow_mut();
            self.popup_resize_session
                .double_click_reset(popup_key, spec, store.popup_sizes_mut())
        }?;
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        Some(reset)
    }

    #[must_use]
    pub fn resolve_popup_desired_size(
        &self,
        popup_key: u64,
        spec: &ResizableSpec,
    ) -> Option<AxisDesiredSize> {
        let store = self.widget_state.borrow();
        self.popup_resize_session
            .resolve_desired_size(popup_key, spec, store.popup_sizes())
    }

    #[must_use]
    pub fn is_persisted_popup_sizes_dirty(&self) -> bool {
        self.widget_state
            .borrow()
            .popup_sizes()
            .is_persistent_dirty()
    }

    #[must_use]
    pub fn take_persisted_popup_sizes_dirty(&mut self) -> bool {
        self.widget_state
            .borrow_mut()
            .popup_sizes_mut()
            .take_persistent_dirty()
    }

    #[must_use]
    pub fn persisted_popup_sizes_revision(&self) -> u64 {
        self.widget_state
            .borrow()
            .popup_sizes()
            .persistent_revision()
    }

    #[must_use]
    pub fn resolve_reorder_layout(
        &self,
        widget_key: u64,
        scope: &UiStateScope,
    ) -> Option<PersistedReorderLayout> {
        self.widget_state
            .borrow()
            .reorder_layouts()
            .resolve(widget_key, scope)
            .cloned()
    }

    pub fn set_reorder_layout_preview(&mut self, widget_key: u64, layout: PersistedReorderLayout) {
        self.widget_state
            .borrow_mut()
            .reorder_layouts_mut()
            .set_preview(widget_key, layout);
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    pub fn cancel_reorder_layout_preview(&mut self, widget_key: u64) -> bool {
        let canceled = self
            .widget_state
            .borrow_mut()
            .reorder_layouts_mut()
            .cancel_preview(widget_key);
        if canceled {
            self.force_rebuild = true;
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        canceled
    }

    pub fn commit_reorder_layout_preview(&mut self, widget_key: u64, scope: &UiStateScope) -> bool {
        self.commit_reorder_layout_preview_with_config(
            widget_key,
            scope,
            &SanitizeConfig::default(),
        )
    }

    pub fn commit_reorder_layout_preview_with_config(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        config: &SanitizeConfig,
    ) -> bool {
        let changed = self
            .widget_state
            .borrow_mut()
            .reorder_layouts_mut()
            .commit_preview_with_config(widget_key, scope, config);
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        changed
    }

    pub fn commit_reorder_layout(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        layout: PersistedReorderLayout,
    ) -> bool {
        self.commit_reorder_layout_with_config(
            widget_key,
            scope,
            layout,
            &SanitizeConfig::default(),
        )
    }

    pub fn commit_reorder_layout_with_config(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        layout: PersistedReorderLayout,
        config: &SanitizeConfig,
    ) -> bool {
        let changed = self
            .widget_state
            .borrow_mut()
            .reorder_layouts_mut()
            .set_with_config(widget_key, scope, layout, config);
        if changed {
            self.force_rebuild = true;
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        changed
    }

    pub fn reset_reorder_layout(&mut self, widget_key: u64, scope: &UiStateScope) -> bool {
        let removed = self
            .widget_state
            .borrow_mut()
            .reorder_layouts_mut()
            .remove(widget_key, scope);
        if removed {
            self.force_rebuild = true;
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        removed
    }

    #[must_use]
    pub fn is_persisted_reorder_dirty(&self) -> bool {
        self.widget_state.borrow().is_persisted_reorder_dirty()
    }

    #[must_use]
    pub fn take_persisted_reorder_dirty(&mut self) -> bool {
        self.widget_state
            .borrow_mut()
            .take_persisted_reorder_dirty()
    }

    #[must_use]
    pub fn persisted_reorder_revision(&self) -> u64 {
        self.widget_state.borrow().persisted_reorder_revision()
    }

    #[must_use]
    pub const fn active_drag_kind(&self) -> ActiveDragKind {
        self.drag_arbitrator.active()
    }

    #[must_use]
    pub const fn global_drag_state(&self) -> &GlobalDragState {
        &self.global_drag_state
    }

    fn build_external_drag_payload_summary(
        payload: &unbound_platform::PlatformDragPayload,
        probe_snapshot: Option<&ExternalDragProbeSnapshot>,
        elevated_mode: bool,
    ) -> DragPayloadSummary {
        if elevated_mode {
            return DragPayloadSummary::new().with_elevated_mode(true);
        }
        let files: Vec<DragPathEntry> = payload
            .files
            .iter()
            .map(|path| {
                let kind = probe_snapshot.map_or(DragEntryKind::Unknown, |snap| snap.kind_of(path));
                DragPathEntry::new(path.clone(), kind)
            })
            .collect();
        let probe_pending =
            !payload.files.is_empty() && !probe_snapshot.is_some_and(|snap| snap.completed);
        let has_text = payload.text.is_some();
        let has_url = payload.url.is_some();
        let has_image = payload.image.is_some();
        let has_virtual_files = !payload.virtual_files.is_empty();
        let mut mime_types = Vec::new();
        if let Some(img) = payload.image.as_ref()
            && !img.mime.trim().is_empty()
        {
            mime_types.push(img.mime.clone());
        }
        for vf in &payload.virtual_files {
            if let Some(mime) = vf.mime.as_deref().map(str::trim).filter(|m| !m.is_empty())
                && !mime_types
                    .iter()
                    .any(|existing: &String| existing.eq_ignore_ascii_case(mime))
            {
                mime_types.push(mime.to_owned());
            }
        }
        let total_count = if !files.is_empty() {
            files.len()
        } else if !payload.virtual_files.is_empty() {
            payload.virtual_files.len()
        } else if has_text || has_url || has_image {
            1
        } else {
            0
        };
        let primary_label = probe_snapshot
            .and_then(|snap| snap.primary_name.clone())
            .or_else(|| {
                payload
                    .files
                    .first()
                    .and_then(|path| extract_path_display_name(path))
            })
            .or_else(|| payload.virtual_files.first().map(|vf| vf.file_name.clone()))
            .or_else(|| payload.url.as_deref().map(extract_url_summary))
            .or_else(|| {
                payload
                    .text
                    .as_deref()
                    .and_then(|t| t.lines().next())
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned)
            });
        DragPayloadSummary {
            total_count,
            files,
            probe_pending,
            elevated_mode: false,
            has_text,
            has_url,
            has_image,
            has_virtual_files,
            mime_types,
            custom_namespaces: Vec::new(),
            custom_type_ids: Vec::new(),
            primary_label,
        }
    }

    fn bump_global_drag_generation(&mut self) {
        self.global_drag_state.generation = self.global_drag_state.generation.saturating_add(1);
        self.ctx.global_drag_state = self.global_drag_state.clone();
        self.ctx.active_drag_kind = self.global_drag_state.kind;
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    fn backfill_external_probe_into_global_drag_state(
        &mut self,
        snapshot: &ExternalDragProbeSnapshot,
    ) -> bool {
        if !self.global_drag_state.is_external_drag() {
            return false;
        }
        let Some(summary) = self.global_drag_state.payload.as_mut() else {
            return false;
        };
        let mut changed = summary.probe_pending;
        summary.probe_pending = false;
        for entry in &mut summary.files {
            let resolved_kind = snapshot.kind_of(&entry.path);
            if entry.kind != resolved_kind {
                entry.kind = resolved_kind;
                if resolved_kind == DragEntryKind::Directory {
                    entry.extension = None;
                }
                changed = true;
            }
        }
        if summary.primary_label.is_none() && snapshot.primary_name.is_some() {
            summary.primary_label = snapshot.primary_name.clone();
            changed = true;
        }
        if changed {
            if let Some(hovered_root) = self.global_drag_state.hovered_target
                && let Some(target) = self
                    .path_picker_drop_targets
                    .iter()
                    .find(|t| t.root_key == hovered_root && !t.blocked_by_modal)
                && let Some(summary) = self.global_drag_state.payload.as_ref()
            {
                let eval = crate::path_picker_drop::evaluate_path_picker_drop_summary(
                    target.mode,
                    &target.accept_extensions,
                    summary,
                );
                self.path_picker_drop_targets_handle.update_hover_state(
                    Some(hovered_root),
                    Some(eval.drop_effect()),
                    eval.rejection().cloned(),
                    true,
                );
            }
            self.bump_global_drag_generation();
        }
        changed
    }

    fn update_external_global_drag_state(
        &mut self,
        summary: DragPayloadSummary,
        cursor: Option<Vec2>,
        effect: DropEffect,
        hovered_target: Option<u64>,
    ) -> bool {
        let external_kind = ActiveDragKind::DataDrag {
            source_window: None,
            is_external: true,
        };
        if self.drag_arbitrator.active() != external_kind
            && self.drag_arbitrator.try_begin(external_kind).is_err()
        {
            return false;
        }
        let now_ms = self.now_ms();
        let pos_f64 = cursor.map_or([0.0, 0.0], |p| [f64::from(p.x), f64::from(p.y)]);
        if self.drag_guard.phase() == DragGuardPhase::Idle {
            let _ = self.drag_guard.begin_external_inbound(pos_f64, now_ms);
        } else if cursor.is_some() {
            let _ = self.drag_guard.on_pointer_move(pos_f64, now_ms);
        }
        let next_guard_phase = self.drag_guard.phase();
        let next_cursor = cursor.map(|p| [p.x, p.y]);
        let semantic_changed = self.global_drag_state.kind != external_kind
            || self.global_drag_state.payload.as_ref() != Some(&summary)
            || self.global_drag_state.effect != effect
            || self.global_drag_state.guard_phase != next_guard_phase
            || self.global_drag_state.hovered_target != hovered_target;
        self.global_drag_state.kind = external_kind;
        self.global_drag_state.payload = Some(summary);
        self.global_drag_state.cursor = next_cursor;
        self.global_drag_state.effect = effect;
        self.global_drag_state.guard_phase = next_guard_phase;
        self.global_drag_state.hovered_target = hovered_target;
        if semantic_changed {
            self.bump_global_drag_generation();
        } else {
            self.ctx.global_drag_state.cursor = next_cursor;
        }
        semantic_changed
    }

    fn clear_global_drag_state_if_active(&mut self) -> bool {
        let was_active = self.global_drag_state.is_active()
            || self.global_drag_state.payload.is_some()
            || self.global_drag_state.hovered_target.is_some()
            || self.global_drag_state.guard_phase != DragGuardPhase::Idle;
        self.global_drag_state.kind = self.drag_arbitrator.active();
        self.global_drag_state.payload = None;
        self.global_drag_state.cursor = None;
        self.global_drag_state.effect = DropEffect::None;
        self.global_drag_state.guard_phase = self.drag_guard.phase();
        self.global_drag_state.hovered_target = None;
        if was_active {
            self.bump_global_drag_generation();
        } else {
            self.ctx.global_drag_state = self.global_drag_state.clone();
            self.ctx.active_drag_kind = self.global_drag_state.kind;
        }
        was_active
    }

    fn sync_non_data_global_drag_kind(&mut self) {
        let current = self.drag_arbitrator.active();
        if self.global_drag_state.kind != current {
            self.global_drag_state.kind = current;
            if !current.is_data_drag() {
                self.global_drag_state.payload = None;
                self.global_drag_state.hovered_target = None;
                self.global_drag_state.effect = DropEffect::None;
            }
            self.global_drag_state.guard_phase = self.drag_guard.phase();
            self.bump_global_drag_generation();
        } else {
            self.ctx.active_drag_kind = current;
            self.ctx.global_drag_state = self.global_drag_state.clone();
        }
    }

    pub fn begin_data_drag(&mut self, summary: DragPayloadSummary) -> Result<(), DragConflict> {
        let cursor = Some(self.ctx.pointer);
        self.begin_data_drag_internal(summary, cursor, DropEffect::Copy)
    }

    fn path_picker_drop_response(
        target: &PathPickerDropTargetInfo,
        eval: &PathPickerDropEvaluation,
    ) -> DropResponse {
        match eval {
            PathPickerDropEvaluation::Accept(_) | PathPickerDropEvaluation::OptimisticAccept(_) => {
                DropResponse::Accept {
                    effect: DropEffect::Copy,
                    target_label: String::new(),
                    highlight_rect: Some([
                        target.rect.origin.x,
                        target.rect.origin.y,
                        target.rect.size.x,
                        target.rect.size.y,
                    ]),
                    safety: DropSafetyClass::Reversible,
                }
            }
            PathPickerDropEvaluation::Reject(reason) => DropResponse::Reject {
                reason: target.labels.format_drop_rejection(target.mode, reason),
            },
        }
    }

    fn sync_in_app_data_drag_hover(&mut self, pos: Vec2, now_ms: u64) -> Option<u64> {
        let hit_target = self.hit_test_path_picker_drop_target(pos).cloned();
        if let Some(target) = hit_target
            && let Some(summary) = self.global_drag_state.payload.as_ref()
        {
            let eval = crate::path_picker_drop::evaluate_path_picker_drop_summary(
                target.mode,
                &target.accept_extensions,
                summary,
            );
            let response = Self::path_picker_drop_response(&target, &eval);
            self.drag_guard.update_hover(
                Some(DropTargetId::new(target.root_key)),
                &response,
                now_ms,
            );
            self.path_picker_drop_targets_handle.update_hover_state(
                Some(target.root_key),
                Some(eval.drop_effect()),
                eval.rejection().cloned(),
                true,
            );
            Some(target.root_key)
        } else {
            self.drag_guard
                .update_hover(None, &DropResponse::Ignore, now_ms);
            self.path_picker_drop_targets_handle
                .update_hover_state(None, None, None, false);
            None
        }
    }

    fn finish_in_app_data_drag_release(&mut self, release_pos: Vec2) -> bool {
        if !self.global_drag_state.is_in_app_data_drag() {
            return false;
        }
        let kind = self.global_drag_state.kind;
        let summary = self.global_drag_state.payload.clone();
        let now_ms = self.now_ms();
        let hit_target = self.hit_test_path_picker_drop_target(release_pos).cloned();
        let mut consumed_by_widget = false;

        if let (Some(target), Some(summary)) = (hit_target, summary) {
            let eval = crate::path_picker_drop::evaluate_path_picker_drop_summary(
                target.mode,
                &target.accept_extensions,
                &summary,
            );
            let response = Self::path_picker_drop_response(&target, &eval);
            let verdict = self.drag_guard.evaluate_release(
                [f64::from(release_pos.x), f64::from(release_pos.y)],
                Some(DropTargetId::new(target.root_key)),
                &response,
                now_ms,
            );
            match (verdict, eval) {
                (
                    DropCommitVerdict::Commit(grant),
                    PathPickerDropEvaluation::Accept(path)
                    | PathPickerDropEvaluation::OptimisticAccept(path),
                ) => {
                    if self.apply_path_picker_drop(&grant, target.root_key, target.input_key, &path)
                    {
                        consumed_by_widget = true;
                    }
                }
                (
                    DropCommitVerdict::Cancel(
                        unbound_workspace::DragGuardCancelReason::TargetRejected,
                    ),
                    PathPickerDropEvaluation::Reject(reason),
                ) => {
                    let message = target.labels.format_drop_rejection(target.mode, &reason);
                    self.last_path_picker_drop_outcome = Some(PathPickerDropOutcome::Rejected {
                        root_key: target.root_key,
                        reason,
                        message,
                    });
                    consumed_by_widget = true;
                }
                (DropCommitVerdict::Cancel(_), _) | (DropCommitVerdict::Commit(_), _) => {}
            }
        } else if self.drag_guard.phase() != DragGuardPhase::Idle {
            let _ = self.drag_guard.cancel();
        }

        let _ = self.drag_arbitrator.end(kind);
        self.set_last_drag_consumed_by_widget(consumed_by_widget);
        self.path_picker_drop_targets_handle.update_hover_state(
            None,
            None,
            None,
            consumed_by_widget,
        );
        self.clear_global_drag_state_if_active();
        consumed_by_widget
    }

    fn begin_data_drag_internal(
        &mut self,
        summary: DragPayloadSummary,
        cursor: Option<Vec2>,
        effect: DropEffect,
    ) -> Result<(), DragConflict> {
        let kind = ActiveDragKind::DataDrag {
            source_window: Some(unbound_workspace::WindowId::new(0)),
            is_external: false,
        };
        self.drag_arbitrator.try_begin(kind)?;
        self.exit_auto_scroll();
        self.set_last_drag_consumed_by_widget(false);
        let now_ms = self.now_ms();
        let origin = cursor.map_or(
            [f64::from(self.ctx.pointer.x), f64::from(self.ctx.pointer.y)],
            |p| [f64::from(p.x), f64::from(p.y)],
        );
        if self.drag_guard.phase() == DragGuardPhase::Idle {
            let _ = self.drag_guard.begin_pointer_down(
                DragGuardProfile::DataPayload,
                origin,
                now_ms,
                1,
                None,
                None,
            );
        }
        self.global_drag_state.kind = kind;
        self.global_drag_state.payload = Some(summary);
        self.global_drag_state.cursor = cursor.map(|p| [p.x, p.y]);
        self.global_drag_state.effect = effect;
        let hovered_target = cursor.and_then(|pos| self.sync_in_app_data_drag_hover(pos, now_ms));
        self.global_drag_state.guard_phase = self.drag_guard.phase();
        self.global_drag_state.hovered_target = hovered_target;
        self.bump_global_drag_generation();
        Ok(())
    }

    pub fn update_data_drag(
        &mut self,
        summary: Option<DragPayloadSummary>,
        cursor: Option<Vec2>,
        effect: Option<DropEffect>,
    ) -> bool {
        if !self.global_drag_state.is_in_app_data_drag() {
            return false;
        }
        let now_ms = self.now_ms();
        if let Some(pos) = cursor {
            let _ = self
                .drag_guard
                .on_pointer_move([f64::from(pos.x), f64::from(pos.y)], now_ms);
            self.global_drag_state.cursor = Some([pos.x, pos.y]);
        } else {
            let _ = self.drag_guard.tick(now_ms);
        }
        if let Some(next_summary) = summary {
            self.global_drag_state.payload = Some(next_summary);
        }
        if let Some(next_effect) = effect {
            self.global_drag_state.effect = next_effect;
        }
        let effective_cursor =
            cursor.or_else(|| self.global_drag_state.cursor.map(|[x, y]| Vec2::new(x, y)));
        let hovered_target =
            effective_cursor.and_then(|pos| self.sync_in_app_data_drag_hover(pos, now_ms));
        self.global_drag_state.guard_phase = self.drag_guard.phase();
        self.global_drag_state.hovered_target = hovered_target;
        self.bump_global_drag_generation();
        true
    }

    pub fn end_data_drag(&mut self) -> bool {
        self.end_data_drag_with_consumption().0
    }

    pub fn end_data_drag_with_consumption(&mut self) -> (bool, bool) {
        if !self.global_drag_state.is_in_app_data_drag() {
            return (false, false);
        }
        let release_pos = self
            .global_drag_state
            .cursor
            .map(|[x, y]| Vec2::new(x, y))
            .unwrap_or(self.ctx.pointer);
        let consumed = self.finish_in_app_data_drag_release(release_pos);
        (true, consumed)
    }

    pub fn begin_workspace_drag(&mut self, kind: ActiveDragKind) -> Result<(), DragConflict> {
        if !kind.is_workspace_drag() {
            return Err(DragConflict {
                active: self.drag_arbitrator.active(),
                requested: kind,
            });
        }
        self.drag_arbitrator.try_begin(kind)?;
        self.exit_auto_scroll();
        self.managed_external_drag_hud = None;
        self.path_picker_drop_targets_handle.clear_hover_state();
        self.sync_non_data_global_drag_kind();
        Ok(())
    }

    pub fn end_workspace_drag(&mut self, kind: ActiveDragKind) -> bool {
        if !kind.is_workspace_drag() {
            return false;
        }
        let ended = self.drag_arbitrator.end(kind);
        self.sync_non_data_global_drag_kind();
        ended
    }

    pub fn cancel_data_drag(&mut self) -> bool {
        if !self.global_drag_state.is_data_drag() {
            return false;
        }
        if self.global_drag_state.is_external_drag() {
            let _ = self.cancel_external_drag_session();
            return true;
        }
        let _ = self
            .drag_guard
            .cancel_with_arbitrator(&mut self.drag_arbitrator);
        self.clear_edge_autoscroll();
        self.clear_global_drag_state_if_active();
        true
    }

    #[must_use]
    pub const fn drag_arbitrator(&self) -> &DragSessionArbitrator {
        &self.drag_arbitrator
    }

    #[must_use]
    pub const fn drag_guard(&self) -> &unbound_workspace::DragGuardSession {
        &self.drag_guard
    }

    pub fn drag_guard_mut(&mut self) -> &mut unbound_workspace::DragGuardSession {
        &mut self.drag_guard
    }

    #[must_use]
    pub const fn drag_guard_config(&self) -> unbound_workspace::DragGuardConfig {
        self.ctx.drag_guard_config
    }

    pub fn set_drag_guard_config(&mut self, config: unbound_workspace::DragGuardConfig) {
        let sanitized = config.sanitized();
        self.ctx.drag_guard_config = sanitized;
        let _ = self.ctx.take_pending_drag_guard_config();
        self.drag_guard.set_config(sanitized);
    }

    pub fn cancel_active_drag_session(&mut self) -> ActiveDragKind {
        let prev = self
            .drag_guard
            .cancel_with_arbitrator(&mut self.drag_arbitrator);
        self.clear_edge_autoscroll();
        self.clear_global_drag_state_if_active();
        self.ctx.marquee_drag_request = None;
        self.ctx.item_reorder_drag_request = None;
        self.ctx.data_drag_requests.clear();
        let _ = self.cancel_pointer();
        prev
    }

    fn is_split_widget_key(&self, key: u64) -> bool {
        let store = self.widget_state.borrow();
        store.get::<unbound_widgets::SplitPaneState>(key).is_some()
            || store
                .get::<unbound_widgets::SplitterBarState>(key)
                .is_some()
    }

    fn is_split_widget_dragging(&self, key: u64) -> bool {
        let store = self.widget_state.borrow();
        store
            .get::<unbound_widgets::SplitPaneState>(key)
            .is_some_and(|st| st.dragging)
            || store
                .get::<unbound_widgets::SplitterBarState>(key)
                .is_some_and(|st| st.dragging)
    }

    fn clear_split_widget_drag(&mut self, key: u64) -> bool {
        let mut store = self.widget_state.borrow_mut();
        let mut cleared = false;
        if let Some(st) = store.get_mut::<unbound_widgets::SplitPaneState>(key)
            && st.dragging
        {
            st.end_drag();
            cleared = true;
        }
        if let Some(st) = store.get_mut::<unbound_widgets::SplitterBarState>(key)
            && (st.dragging || st.snapped || st.drag_origin.is_some())
        {
            st.dragging = false;
            st.snapped = false;
            st.drag_origin = None;
            cleared = true;
        }
        cleared
    }

    #[must_use]
    pub fn is_split_dragging(&self) -> bool {
        if self.active_split_drag.is_some() {
            return true;
        }
        self.pointer_gesture_absorption
            .active_widget_owner()
            .is_some_and(|owner_key| self.is_split_widget_dragging(owner_key))
    }

    pub fn begin_marquee_select(&mut self, region_id: u64) -> Result<(), DragConflict> {
        self.drag_arbitrator
            .begin_marquee_select(unbound_workspace::WindowId::new(0), region_id)?;
        self.exit_auto_scroll();
        self.sync_non_data_global_drag_kind();
        self.ctx.marquee_drag_request = None;
        Ok(())
    }

    pub fn finish_marquee_select(&mut self, region_id: u64) -> bool {
        let ended = self
            .drag_arbitrator
            .finish_marquee_select(unbound_workspace::WindowId::new(0), region_id);
        self.sync_non_data_global_drag_kind();
        self.ctx.marquee_drag_request = None;
        ended
    }

    pub fn cancel_marquee_select(&mut self) -> bool {
        let cancelled = self.drag_arbitrator.cancel_marquee_select();
        if cancelled {
            self.clear_edge_autoscroll();
        }
        self.sync_non_data_global_drag_kind();
        self.ctx.marquee_drag_request = None;
        cancelled
    }

    pub fn begin_item_reorder(&mut self, list_id: u64, item_id: u64) -> Result<(), DragConflict> {
        self.drag_arbitrator.begin_item_reorder(
            unbound_workspace::WindowId::new(0),
            list_id,
            item_id,
        )?;
        self.exit_auto_scroll();
        self.sync_non_data_global_drag_kind();
        self.ctx.item_reorder_drag_request = None;
        Ok(())
    }

    pub fn finish_item_reorder(&mut self, list_id: u64, item_id: u64) -> bool {
        let ended = self.drag_arbitrator.finish_item_reorder(
            unbound_workspace::WindowId::new(0),
            list_id,
            item_id,
        );
        self.sync_non_data_global_drag_kind();
        self.ctx.item_reorder_drag_request = None;
        ended
    }

    pub fn cancel_item_reorder(&mut self) -> bool {
        let cancelled = self.drag_arbitrator.cancel_item_reorder();
        if cancelled {
            self.clear_edge_autoscroll();
        }
        self.sync_non_data_global_drag_kind();
        self.ctx.item_reorder_drag_request = None;
        cancelled
    }

    fn sync_marquee_drag_request(&mut self) {
        if let Some(req) = self.ctx.marquee_drag_request.take() {
            match req {
                MarqueeDragRequest::Begin(region_id) => {
                    let _ = self.begin_marquee_select(region_id);
                }
                MarqueeDragRequest::Finish(region_id) => {
                    let _ = self.finish_marquee_select(region_id);
                }
                MarqueeDragRequest::Cancel => {
                    let _ = self.cancel_marquee_select();
                }
            }
        }
        if let Some(req) = self.ctx.item_reorder_drag_request.take() {
            match req {
                ItemReorderDragRequest::Begin { list_id, item_id } => {
                    let _ = self.begin_item_reorder(list_id, item_id);
                }
                ItemReorderDragRequest::Finish { list_id, item_id } => {
                    let _ = self.finish_item_reorder(list_id, item_id);
                }
                ItemReorderDragRequest::Cancel => {
                    let _ = self.cancel_item_reorder();
                }
            }
        }
        if !self.ctx.data_drag_requests.is_empty() {
            let reqs = core::mem::take(&mut self.ctx.data_drag_requests);
            for req in reqs {
                match req {
                    DataDragRequest::Begin {
                        summary,
                        cursor,
                        effect,
                    } => {
                        let _ = self.begin_data_drag_internal(summary, cursor, effect);
                    }
                    DataDragRequest::Update {
                        summary,
                        cursor,
                        effect,
                    } => {
                        let _ = self.update_data_drag(summary, cursor, effect);
                    }
                    DataDragRequest::End => {
                        let _ = self.end_data_drag();
                    }
                    DataDragRequest::Cancel => {
                        let _ = self.cancel_data_drag();
                    }
                }
            }
        }
        self.ctx.active_drag_kind = self.drag_arbitrator.active();
        self.ctx.global_drag_state = self.global_drag_state.clone();
    }

    #[must_use]
    pub fn router(&self) -> &Router {
        &self.router
    }

    pub fn request_external_file_drag(
        &mut self,
        request: unbound_platform::OutboundFileDragRequest,
    ) {
        self.window_commands
            .push(WindowCommand::BeginExternalFileDrag(request));
    }

    pub fn request_external_drag(&mut self, request: unbound_platform::OutboundDragRequest) {
        self.window_commands
            .push(WindowCommand::BeginExternalDrag(request));
    }

    pub fn set_throttle_policy(&mut self, policy: unbound_platform::RenderThrottlePolicy) {
        self.window_commands
            .push(WindowCommand::SetThrottlePolicy(policy));
    }

    pub fn exit_app(&mut self) {
        self.window_commands.push(WindowCommand::ExitApp);
    }

    pub fn invoke_on_app_exit(&mut self) {
        if self.app_exit_invoked {
            return;
        }
        self.app_exit_invoked = true;
        self.app.on_app_exit(&mut self.state, &mut self.ctx);
        self.ctx.pending_window_commands.clear();
        self.window_commands.clear();
    }

    pub fn update_floating_policy(
        &mut self,
        id: unbound_platform::WindowId,
        policy: unbound_platform::FloatingWindowPolicy,
    ) {
        self.window_commands
            .push(WindowCommand::UpdateFloatingPolicy { id, policy });
    }

    pub fn set_always_on_top(&mut self, topmost: bool) {
        self.window_commands
            .push(WindowCommand::SetAlwaysOnTop(topmost));
    }

    pub fn set_native_hwnd(&mut self, hwnd: Option<isize>) {
        self.ctx.native_hwnd = hwnd.filter(|&h| h != 0);
    }

    #[must_use]
    pub const fn normal_bounds(&self) -> Option<unbound_platform::ScreenRect> {
        self.ctx.normal_bounds()
    }

    #[must_use]
    pub const fn is_text_input_active(&self) -> bool {
        self.ctx.is_text_input_active()
    }

    #[must_use]
    pub fn text_input_value(&self, key: u64) -> Option<String> {
        self.ctx.text_input_value(key)
    }

    pub fn set_text_input_value(&mut self, key: u64, text: impl Into<String>) {
        self.ctx.set_text_input_value(key, text);
    }

    #[must_use]
    pub const fn outer_position(&self) -> (i32, i32) {
        self.ctx.outer_position()
    }

    #[must_use]
    pub const fn outer_bounds(&self) -> unbound_platform::ScreenRect {
        self.ctx.outer_bounds()
    }

    pub fn set_dock_drop_enabled(&mut self, enabled: bool) {
        self.ctx.set_dock_drop_enabled(enabled);
    }

    #[must_use]
    pub const fn dock_drop_enabled(&self) -> bool {
        self.ctx.dock_drop_enabled()
    }

    pub fn sync_drag_proxy_ghost(
        &mut self,
        title: impl Into<String>,
        screen_rect: unbound_platform::ScreenRect,
        visible: bool,
    ) {
        self.window_commands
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
        self.window_commands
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

    pub fn set_drag_proxy_content(&mut self, content: Option<DragProxyContent>) {
        self.drag_proxy_content = content;
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    #[must_use]
    pub fn drag_proxy_content(&self) -> Option<&DragProxyContent> {
        self.drag_proxy_content.as_ref()
    }

    fn emit_drag_proxy_view(view: &mut ViewBuilder<'_>, viewport: Vec2, content: DragProxyContent) {
        const DRAG_PROXY_ROOT_KEY: u64 = 0xD2A6_9001_0000_0001;
        const DRAG_PROXY_WIDGET_KEY: u64 = 0xD2A6_9001_0000_0002;
        const DRAG_PROXY_Z_BASE: u16 = LayerTier::TOP_MOST_BASE;

        let vp_w = viewport.x.max(1.0);
        let vp_h = viewport.y.max(1.0);
        let z_saved = core::mem::replace(&mut view.z_base, DRAG_PROXY_Z_BASE);
        view.scope(DRAG_PROXY_ROOT_KEY, |ui| {
            let has_preview = content.preview_snapshot.is_some()
                || content.preview_texture_slot.is_some()
                || (content.preview_size.x > 0.5 && content.preview_size.y > 0.5);

            if !has_preview && content.total_count <= 1 && content.layout.is_none() {
                let mut hud_desc = RawNodeDesc::container()
                    .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                        DRAG_PROXY_Z_BASE,
                    )))
                    .flags(NodeFlags::POINTER_THROUGH);
                hud_desc.max_width = unbound_abi::Dim::px(vp_w);
                hud_desc.max_height = unbound_abi::Dim::px(vp_h);
                let root_desc = RawNodeDesc::container()
                    .absolute()
                    .bounds(0.0, 0.0, vp_w, vp_h)
                    .flags(NodeFlags::POINTER_THROUGH)
                    .align(unbound_abi::Align::Center)
                    .justify(unbound_abi::Justify::Center);
                ui.container(DRAG_PROXY_ROOT_KEY ^ 0x1, root_desc, |inner| {
                    inner.add_with_layout(
                        DRAG_PROXY_WIDGET_KEY,
                        hud_desc,
                        unbound_widgets::DragFeedbackHudWidget::new(content.hud_spec, 0)
                            .with_surface_override(unbound_widgets::SurfaceOverride::Style(
                                unbound_widgets::SurfaceStyle::Translucent,
                            )),
                    );
                });
                return;
            }

            let preview = if let Some(tex_slot) = content.preview_texture_slot {
                unbound_widgets::DragCompositePreview::Texture {
                    tex_slot,
                    uv_rect: [0.0, 0.0, 1.0, 1.0],
                    corner_radius: content.corner_radius,
                    opacity: content.opacity,
                }
            } else if let Some(snapshot) = content.preview_snapshot {
                unbound_widgets::DragCompositePreview::Snapshot(snapshot)
            } else {
                unbound_widgets::DragCompositePreview::None
            };

            let layout = content.layout.unwrap_or_else(|| {
                let cfg = unbound_widgets::DragCompositeLayoutConfig {
                    cursor_offset: Vec2::new(4.0, 4.0),
                    ..unbound_widgets::DragCompositeLayoutConfig::default()
                };
                unbound_widgets::DragCompositeLayout::solve(
                    Vec2::ZERO,
                    Rect::new(0.0, 0.0, vp_w, vp_h),
                    Vec2::new(
                        content.preview_size.x.max(1.0),
                        content.preview_size.y.max(1.0),
                    ),
                    content.total_count,
                    &content.hud_spec,
                    &cfg,
                    0,
                )
            });

            let mut layout = layout;
            let target_w = layout.window_bounds.size.x.max(1.0).min(vp_w);
            let target_h = layout.window_bounds.size.y.max(1.0).min(vp_h);
            let win_top = layout.window_bounds.origin.y;
            let max_hud_bottom = win_top + target_h;
            if layout.hud_rect.max().y > max_hud_bottom {
                let avail_h = (max_hud_bottom - layout.hud_rect.origin.y).max(1.0);
                layout.hud_rect.size.y = avail_h.min(layout.hud_rect.size.y);
            }
            let win_left = layout.window_bounds.origin.x;
            let max_hud_right = win_left + target_w;
            if layout.hud_rect.max().x > max_hud_right {
                let avail_w = (max_hud_right - layout.hud_rect.origin.x).max(1.0);
                layout.hud_rect.size.x = avail_w.min(layout.hud_rect.size.x);
            }
            let desc = RawNodeDesc::container()
                .absolute()
                .bounds(0.0, 0.0, target_w, target_h)
                .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                    layout.preview_z,
                )))
                .flags(NodeFlags::POINTER_THROUGH);
            ui.add_with_layout(
                DRAG_PROXY_WIDGET_KEY,
                desc,
                unbound_widgets::DragCompositeWidget::new(preview, content.hud_spec, layout)
                    .with_surface_override(unbound_widgets::SurfaceOverride::Style(
                        unbound_widgets::SurfaceStyle::Translucent,
                    )),
            );
        });
        view.z_base = z_saved;
    }

    pub fn notify_external_file_drag_finished(
        &mut self,
        outcome: unbound_platform::OutboundFileDragOutcome,
    ) -> DirtyFlags {
        self.outbound_drag_active = false;
        let flags = self.dispatch(AppEvent::ExternalFileDragFinished(outcome));
        self.mark(flags);
        flags
    }

    pub fn notify_external_drag_feedback(
        &mut self,
        feedback: unbound_platform::ExternalDragFeedback,
    ) -> DirtyFlags {
        let flags = self.dispatch(AppEvent::ExternalDragFeedback(feedback));
        self.mark(flags);
        flags
    }

    pub fn set_native_popup_detached_render(&mut self, id: u64, detached: bool) -> DirtyFlags {
        let changed = if detached {
            self.detached_native_popup_overlays.insert(id)
        } else {
            self.detached_native_popup_overlays.remove(&id)
        };
        if changed {
            self.force_rebuild = true;
            let flags = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
            self.mark(flags);
            flags
        } else {
            DirtyFlags::NONE
        }
    }

    #[must_use]
    pub fn is_native_popup_detached_render(&self, id: u64) -> bool {
        self.detached_native_popup_overlays.contains(&id)
    }

    pub fn notify_native_popup_dismissed(&mut self, id: u64) -> DirtyFlags {
        let suppress_anchors = self
            .overlays
            .stack()
            .entries()
            .iter()
            .rev()
            .find(|entry| entry.node == id)
            .and_then(|entry| {
                let geometry_anchor = entry.geometry_anchor.filter(|&k| k != 0);
                let lifecycle_anchor = entry.lifecycle_anchor.filter(|&k| k != 0);
                (geometry_anchor.is_some() || lifecycle_anchor.is_some())
                    .then_some((geometry_anchor, lifecycle_anchor))
            });
        if let Some((geometry_anchor, lifecycle_anchor)) = suppress_anchors {
            self.native_popup_dismiss_suppress = Some(NativePopupAnchorSuppress {
                geometry_anchor,
                lifecycle_anchor,
                dismissed_at: self.time,
            });
        }
        self.active_native_popups.remove(&id);
        self.detached_native_popup_overlays.remove(&id);
        let _ = self
            .overlays
            .close(id, &mut self.focus, self.collector.focus_tree());
        self.sync_focus_context();
        self.sync_overlay_context();
        let flags = self
            .dispatch(AppEvent::NativePopupDismissed { id })
            .merge(DirtyFlags::PAINT | DirtyFlags::LAYOUT);
        self.mark(flags);
        flags
    }

    pub fn notify_system_accent_changed(&mut self, color: unbound_math::Color) -> DirtyFlags {
        self.ctx.os_system_accent = Some(color);
        let flags = self
            .dispatch(AppEvent::SystemAccentChanged { color })
            .merge(DirtyFlags::PAINT);
        self.force_rebuild = true;
        self.mark(flags);
        flags
    }

    pub fn notify_system_transparency_changed(&mut self, enabled: bool) -> DirtyFlags {
        self.ctx.os_transparency_enabled = enabled;
        self.ctx.transparency_enabled = enabled;
        let flags = self
            .dispatch(AppEvent::SystemTransparencyChanged { enabled })
            .merge(DirtyFlags::PAINT);
        self.force_rebuild = true;
        self.mark(flags);
        flags
    }

    pub fn notify_system_wallpaper_changed(&mut self) -> DirtyFlags {
        let flags = self
            .dispatch(AppEvent::SystemWallpaperChanged)
            .merge(DirtyFlags::PAINT);
        self.mark(flags);
        flags
    }

    pub fn notify_display_topology_changed(&mut self) -> DirtyFlags {
        let flags = self
            .dispatch(AppEvent::DisplayTopologyChanged)
            .merge(DirtyFlags::PAINT);
        self.mark(flags);
        flags
    }

    pub fn notify_virtual_desktop_changed(&mut self) -> DirtyFlags {
        let flags = self
            .dispatch(AppEvent::VirtualDesktopChanged)
            .merge(DirtyFlags::PAINT);
        self.mark(flags);
        flags
    }

    pub fn notify_system_session_event(&mut self, event: SystemSessionEvent) -> DirtyFlags {
        let flags = self.dispatch(AppEvent::SystemSession(event));
        self.mark(flags);
        flags
    }

    pub fn notify_high_contrast_changed(&mut self, enabled: bool) -> DirtyFlags {
        if self.ctx.follow_system_theme {
            let next = if enabled {
                ThemeKind::HighContrast
            } else if self.ctx.os_dark_mode {
                ThemeKind::Dark
            } else {
                ThemeKind::Light
            };
            self.set_theme(next);
            DirtyFlags::ALL
        } else {
            DirtyFlags::NONE
        }
    }

    #[must_use]
    pub const fn is_always_on_top(&self) -> bool {
        self.ctx.window_always_on_top
    }

    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.ctx
            .pending_window_commands
            .push(WindowCommand::SetFullscreen(fullscreen));
    }

    #[must_use]
    pub const fn is_fullscreen(&self) -> bool {
        self.ctx.window_fullscreen
    }

    #[must_use]
    pub const fn is_maximized(&self) -> bool {
        self.ctx.window_maximized
    }

    #[must_use]
    pub fn active_caption_buttons_width(&self) -> f32 {
        self.primary_title_bar_binding()
            .map_or(0.0, |b| b.caption_buttons_width)
    }

    #[must_use]
    pub fn app(&self) -> &A {
        &self.app
    }

    #[must_use]
    pub fn last_layout_stats(&self) -> LayoutStats {
        self.last_layout_stats
    }

    fn sync_native_popups(&mut self) {
        if self.popup_resize_session.suppresses_native_popup_sync() {
            return;
        }
        let vp_w = self.ctx.viewport.x;
        let vp_h = self.ctx.viewport.y;
        let scale = self.ctx.effective_scale();
        let mut desired: FxHashMap<u64, unbound_platform::PopupWindowConfig> = FxHashMap::default();
        for entry in self.overlays.stack().visible_entries() {
            let b = entry.bounds;
            if b.width() <= 0.0 || b.height() <= 0.0 {
                continue;
            }
            let overflows =
                b.origin.x < 0.0 || b.origin.y < 0.0 || b.max().x > vp_w || b.max().y > vp_h;
            if !overflows && !entry.prefer_native_popup {
                continue;
            }
            let screen_rect = unbound_platform::ScreenRect::new(
                self.window_screen_origin.0 + (b.origin.x * scale).round() as i32,
                self.window_screen_origin.1 + (b.origin.y * scale).round() as i32,
                (b.width() * scale).round().max(1.0) as u32,
                (b.height() * scale).round().max(1.0) as u32,
            );
            let anchor_rect = unbound_platform::ScreenRect::new(
                (b.origin.x * scale).round() as i32,
                (b.origin.y * scale).round() as i32,
                (b.width() * scale).round().max(1.0) as u32,
                (b.height() * scale).round().max(1.0) as u32,
            );
            let click_through =
                matches!(entry.kind, unbound_widgets::overlay::OverlayKind::Tooltip);
            let config =
                unbound_platform::PopupWindowConfig::new(self.window_owner_id, screen_rect)
                    .with_anchor_rect(anchor_rect)
                    .with_click_through(click_through);
            desired.insert(entry.node, config);
        }

        for (&id, &config) in &desired {
            if self.active_native_popups.get(&id) != Some(&config) {
                self.active_native_popups.insert(id, config);
                self.window_commands
                    .push(WindowCommand::SyncNativePopup { id, config });
            }
        }
        let stale: Vec<u64> = self
            .active_native_popups
            .keys()
            .copied()
            .filter(|id| !desired.contains_key(id))
            .collect();
        for id in stale {
            self.active_native_popups.remove(&id);
            self.detached_native_popup_overlays.remove(&id);
            self.window_commands
                .push(WindowCommand::CloseNativePopup { id });
        }
    }

    #[inline(never)]
    pub(crate) fn measure_pending_widgets(
        &mut self,
        raster_scale: f32,
        dirty_boundaries: &mut Vec<NodeId>,
    ) {
        {
            let mut text_ctx = unbound_widgets::TextCtx {
                engine: &mut self.text_engine,
                cache: &mut self.glyph_cache,
                atlas_clock: self.frame_count,
                raster_scale,
                caret_blink_visible: true,
            };
            for entry in &self.pending {
                let intrinsic = match &entry.spec {
                    WidgetSpec::UiWidget(w) => {
                        let wrap_alert = w
                            .as_any()
                            .downcast_ref::<unbound_widgets::AlertDesc>()
                            .is_some_and(|alert| {
                                alert.rect.height() <= 0.0
                                    && self
                                        .world
                                        .get(entry.node)
                                        .is_some_and(|n| n.desc.has(NodeFlags::WRAP))
                                    && self.world.text(entry.node).is_some()
                            });
                        let wrap_text = w
                            .as_any()
                            .downcast_ref::<crate::dialogs::WrappedTextDesc>()
                            .is_some()
                            && self
                                .world
                                .get(entry.node)
                                .is_some_and(|n| n.desc.has(NodeFlags::WRAP))
                            && self.world.text(entry.node).is_some();
                        if wrap_alert || wrap_text {
                            None
                        } else {
                            Some(w.intrinsic_size_erased(&mut text_ctx))
                        }
                    }
                    WidgetSpec::Progress { desc, .. } => Some(
                        unbound_widgets::UiWidget::intrinsic_size(desc, &mut text_ctx),
                    ),
                    WidgetSpec::Badge(bg) => {
                        Some(unbound_widgets::UiWidget::intrinsic_size(bg, &mut text_ctx))
                    }
                    WidgetSpec::Divider(div) => Some(unbound_widgets::UiWidget::intrinsic_size(
                        div,
                        &mut text_ctx,
                    )),
                    WidgetSpec::TextInline { text, style, .. } => {
                        let font_scale = self.ctx.font_scale();
                        let scaled_size = (style.font_size * font_scale).max(1.0);
                        if text.is_empty() {
                            Some(Vec2::new(0.0, (scaled_size * 1.35).ceil()))
                        } else {
                            let measured = text_ctx.measure_line(text, scaled_size, style.weight);
                            Some(Vec2::new(
                                measured.x.ceil() + 2.0,
                                measured.y.max(scaled_size * 1.35).ceil(),
                            ))
                        }
                    }
                    WidgetSpec::RichTextLine(desc) => {
                        if desc.word_wrap {
                            None
                        } else {
                            let font_scale = self.ctx.font_scale();
                            let base = scale_text_style(&desc.effective_base_style(), font_scale);
                            let mut spans = desc.effective_spans();
                            if (font_scale - 1.0).abs() > 1e-4 {
                                for span in &mut spans {
                                    span.style = scale_text_style(&span.style, font_scale);
                                }
                            }
                            if desc.text.is_empty() {
                                Some(Vec2::new(0.0, (base.font_size * 1.35).ceil()))
                            } else {
                                let measured =
                                    text_ctx.measure_rich_line(&desc.text, &base, &spans);
                                Some(Vec2::new(
                                    measured.x.ceil() + 2.0,
                                    measured.y.max(base.font_size * 1.35).ceil(),
                                ))
                            }
                        }
                    }
                    WidgetSpec::Image(img) => (img.rect.width() > 0.0 || img.rect.height() > 0.0)
                        .then_some(Vec2::new(img.rect.width(), img.rect.height())),
                    WidgetSpec::ProceduralGrid(grid) => (grid.rect.width() > 0.0
                        || grid.rect.height() > 0.0)
                        .then_some(Vec2::new(grid.rect.width(), grid.rect.height())),
                    WidgetSpec::GradientSurface(grad) => (grad.rect.width() > 0.0
                        || grad.rect.height() > 0.0)
                        .then_some(Vec2::new(grad.rect.width(), grad.rect.height())),
                    WidgetSpec::Checkerboard(cb) => (cb.rect.width() > 0.0
                        || cb.rect.height() > 0.0)
                        .then_some(Vec2::new(cb.rect.width(), cb.rect.height())),
                    WidgetSpec::ExternalImage(desc) => {
                        Some(Vec2::new(desc.size.x.max(0.0), desc.size.y.max(0.0)))
                    }
                    WidgetSpec::Gizmo { desc, .. } => Some(desc.bounds.size),
                    WidgetSpec::VideoSurface(desc) => {
                        Some(Vec2::new(desc.size.x.max(0.0), desc.size.y.max(0.0)))
                    }
                    WidgetSpec::SettingsPreviewCard(desc) => Some(desc.effective_size()),
                    WidgetSpec::CustomViewport(spec) => {
                        let size = spec.size;
                        (size.x.is_finite() && size.y.is_finite() && size.x > 0.0 && size.y > 0.0)
                            .then_some(size)
                    }
                    WidgetSpec::CanvasDrawList { bounds_hint, .. } => bounds_hint
                        .filter(|s| s.x.is_finite() && s.y.is_finite() && s.x > 0.0 && s.y > 0.0),
                    WidgetSpec::TreeView(spec) => (spec.desc.rect.width() > 0.0
                        && spec.desc.rect.height() > 0.0)
                        .then_some(Vec2::new(spec.desc.rect.width(), spec.desc.rect.height())),
                    WidgetSpec::DagTable(spec) => (spec.desc.rect.width() > 0.0
                        && spec.desc.rect.height() > 0.0)
                        .then_some(Vec2::new(spec.desc.rect.width(), spec.desc.rect.height())),
                    WidgetSpec::InlineBadgeStrip(spec) => (spec.desc.container_rect.width() > 0.0
                        && spec.desc.container_rect.height() > 0.0)
                        .then_some(Vec2::new(
                            spec.desc.container_rect.width(),
                            spec.desc.container_rect.height(),
                        )),
                    WidgetSpec::ColumnHeaderBar(spec) => {
                        (spec.desc.rect.width() > 0.0).then_some(Vec2::new(
                            spec.desc.rect.width(),
                            if spec.desc.rect.height() > 0.0 {
                                spec.desc.rect.height()
                            } else {
                                unbound_widgets::COLUMN_HEADER_BAR_HEIGHT
                            },
                        ))
                    }
                    WidgetSpec::Minimap { desc, .. } => (desc.rect.width() > 0.0
                        || desc.rect.height() > 0.0)
                        .then_some(Vec2::new(desc.rect.width(), desc.rect.height())),
                    WidgetSpec::TooltipShell { desc, .. } => Some(desc.size),
                    WidgetSpec::ContextMenu(spec) => {
                        Some(Vec2::new(spec.desc.rect.width(), spec.desc.rect.height()))
                    }
                    WidgetSpec::CommandPalette(spec) => {
                        Some(Vec2::new(spec.desc.rect.width(), spec.desc.rect.height()))
                    }
                    WidgetSpec::Text { .. }
                    | WidgetSpec::BoxSurface { .. }
                    | WidgetSpec::BoxOutline { .. }
                    | WidgetSpec::InteractiveHit { .. }
                    | WidgetSpec::TitleBarSlotShield
                    | WidgetSpec::ClipScopeBegin { .. }
                    | WidgetSpec::ClipScopeEnd
                    | WidgetSpec::ScrollScopeBegin(_)
                    | WidgetSpec::ScrollScopeEnd
                    | WidgetSpec::VirtualViewportScopeBegin { .. }
                    | WidgetSpec::VirtualViewportScopeEnd
                    | WidgetSpec::FocusScopeBegin(_)
                    | WidgetSpec::FocusScopeEnd
                    | WidgetSpec::RawOutput(_)
                    | WidgetSpec::CustomLayoutWidget { .. }
                    | WidgetSpec::MarqueeOverlay { .. }
                    | WidgetSpec::SurfaceChrome(_)
                    | WidgetSpec::TransformScopeBegin { .. }
                    | WidgetSpec::TransformScopeEnd
                    | WidgetSpec::OpacityScopeBegin { .. }
                    | WidgetSpec::OpacityScopeEnd
                    | WidgetSpec::OpaqueSurfaceScopeBegin
                    | WidgetSpec::OpaqueSurfaceScopeEnd
                    | WidgetSpec::RedactionScopeBegin { .. }
                    | WidgetSpec::RedactionScopeEnd
                    | WidgetSpec::PopupSlideScopeBegin { .. }
                    | WidgetSpec::PopupSlideScopeEnd
                    | WidgetSpec::LayoutTransitionScopeBegin { .. }
                    | WidgetSpec::LayoutTransitionScopeEnd { .. }
                    | WidgetSpec::LayoutTransitionItemBegin { .. }
                    | WidgetSpec::LayoutTransitionItemEnd { .. }
                    | WidgetSpec::LayoutTransitionSuppress(_)
                    | WidgetSpec::OverlayLayoutTransitionBegin { .. }
                    | WidgetSpec::OverlayLayoutTransitionEnd { .. }
                    | WidgetSpec::CanvasTileLayer { .. } => None,
                };
                if let Some(size) = intrinsic {
                    let changed = self.world.get_mut(entry.node).is_some_and(|data| {
                        let prev = data.measure;
                        data.measure = Some(size);
                        prev != Some(size)
                    });
                    if changed {
                        self.world.mark_layout_dirty(entry.node);
                    }
                }
            }
        }
        let measured_boundaries = self.world.dirty_boundaries();
        if !measured_boundaries.is_empty() {
            dirty_boundaries.extend(measured_boundaries);
            dirty_boundaries.sort_by_key(|id| (self.world.get(*id).map_or(0, |n| n.depth), *id));
            dirty_boundaries.dedup();
        }
    }

    fn find_dragging_split_pane(&self, candidates: &[u64]) -> Option<u64> {
        candidates
            .iter()
            .copied()
            .find(|key| self.is_split_widget_dragging(*key))
    }

    fn reduce_absorbed_widget_event(
        &mut self,
        owner_key: u64,
        raw_target: Option<u64>,
        w_evt: unbound_widgets::WidgetInputEvent,
        rebuild_on_change: bool,
    ) -> DirtyFlags {
        let Some((rect, widget)) = self.mounted_widgets.get(&owner_key).cloned() else {
            return DirtyFlags::NONE;
        };
        let sub_key = raw_target.filter(|&k| k != owner_key);
        let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(owner_key)
            .with_sub_key(sub_key)
            .with_now_ms((self.time.max(0.0) * 1000.0).round() as u64)
            .with_modifiers(self.current_pointer_modifiers());
        let mut store = self.widget_state.borrow_mut();
        let reduce_outcome = widget.reduce_erased(owner_key, rect, &w_evt, &reduce_ctx, &mut store);
        let pending_copy =
            Self::take_widget_pending_clipboard_copy(widget.as_ref(), owner_key, &mut store);
        drop(store);
        if let Some(copy_text) = pending_copy {
            self.ctx.clipboard_set(&copy_text);
        }
        let mut dirty = DirtyFlags::NONE;
        if reduce_outcome.is_consumed() {
            let is_split_pane = self.is_split_widget_key(owner_key);
            if rebuild_on_change || is_split_pane {
                self.force_rebuild = true;
                dirty = dirty.merge(DirtyFlags::ALL);
            } else if self.sync_form_binding(owner_key) {
                dirty = dirty.merge(DirtyFlags::ALL);
            } else {
                dirty = dirty.merge(DirtyFlags::PAINT);
            }
        }
        if dirty != DirtyFlags::NONE {
            self.mark(dirty);
        }
        dirty
    }

    fn dispatch_lifecycle(&mut self) {
        let occluding = self.window_content_overlay.is_occluding_background();
        let changes = {
            let mut store = self.widget_state.borrow_mut();
            for (&id, persistence) in &self.managed_scroll_area_persistence {
                if matches!(persistence, unbound_widgets::ScrollPersistence::Persist(_)) {
                    store.retain_key(id);
                }
            }
            store.end_frame_with_occlusion(occluding)
        };
        let mut flags = DirtyFlags::NONE;
        for key in &changes.unmounted {
            flags = flags.merge(
                self.app
                    .lifecycle(&mut self.state, LifecycleEvent::Unmounted(*key)),
            );
        }
        for key in &changes.mounted {
            flags = flags.merge(
                self.app
                    .lifecycle(&mut self.state, LifecycleEvent::Mounted(*key)),
            );
        }

        let focused = self.ctx.focused_raw();
        if focused != self.last_focused {
            if let Some(previous) = self.last_focused {
                flags = flags.merge(
                    self.app
                        .lifecycle(&mut self.state, LifecycleEvent::Blurred(previous)),
                );
            }
            if let Some(current) = focused {
                flags = flags.merge(
                    self.app
                        .lifecycle(&mut self.state, LifecycleEvent::Focused(current)),
                );
            }
            self.last_focused = focused;
        }
        self.mark(flags);
    }

    pub fn dispatch(&mut self, event: AppEvent) -> DirtyFlags {
        self.dispatch_outcome(event).dirty
    }

    #[must_use]
    pub fn last_event_trace(&self) -> Option<&EventTrace> {
        self.inspector.last_event()
    }

    fn resolves_to_world_node(&self, key: u64) -> bool {
        self.node_keys.contains_key(&key)
            || self.world.find_key(key).is_some()
            || self.hit_owners.get(&key).is_some_and(|owner| {
                self.node_keys.contains_key(owner) || self.world.find_key(*owner).is_some()
            })
    }

    fn is_tree_toggle_target(&self, target: u64) -> bool {
        let Some(sem) = self.collector.semantics.get(target) else {
            return false;
        };
        if sem.role != accesskit::Role::Button || sem.label != "Toggle branch" {
            return false;
        }
        let row_id = unbound_widgets::tree_toggle_node(target);
        self.collector
            .semantics
            .get(row_id)
            .is_some_and(|row_sem| row_sem.role == accesskit::Role::TreeItem)
    }

    fn is_portal_boundary(&self, key: u64, id: NodeId) -> bool {
        self.is_overlay_or_portal_root(key, id)
            || self
                .world
                .get(id)
                .is_some_and(|data| data.desc.has(NodeFlags::STOP_POINTER_BUBBLE))
    }

    pub(crate) fn ancestors_of(&self, start_key: u64) -> Vec<u64> {
        self.ancestors_with_boundary(start_key, false)
    }

    fn ancestors_with_boundary(&self, start_key: u64, wheel_channel: bool) -> Vec<u64> {
        let mut path = vec![start_key];
        let owner_key = self.hit_owners.get(&start_key).copied();
        let Some(mut curr_id) = self
            .node_keys
            .get(&start_key)
            .copied()
            .or_else(|| owner_key.and_then(|k| self.node_keys.get(&k).copied()))
            .or_else(|| self.world.find_key(start_key))
            .or_else(|| owner_key.and_then(|k| self.world.find_key(k)))
        else {
            return path;
        };
        if let Some(owner) = owner_key.filter(|k| *k != start_key && !path.contains(k)) {
            path.push(owner);
        }
        let is_boundary = |k: u64, id: NodeId| {
            if wheel_channel {
                self.is_wheel_boundary(k, id)
            } else {
                self.is_portal_boundary(k, id)
            }
        };
        if is_boundary(start_key, curr_id)
            || owner_key.is_some_and(|owner| is_boundary(owner, curr_id))
        {
            return path;
        }
        let mut seen = FxHashSet::default();
        seen.insert(start_key);
        if let Some(owner) = owner_key {
            seen.insert(owner);
        }
        for _ in 0..MAX_BUBBLE_DEPTH {
            let Some(data) = self.world.get(curr_id) else {
                break;
            };
            let parent_id = data.parent;
            if parent_id == curr_id {
                break;
            }
            let Some(parent_data) = self.world.get(parent_id) else {
                break;
            };
            let parent_key = parent_data.desc.key;
            if parent_key != 0 && seen.insert(parent_key) {
                path.push(parent_key);
                if is_boundary(parent_key, parent_id) {
                    break;
                }
            }
            curr_id = parent_id;
        }
        path
    }

    fn dispatch_bubbling(
        &mut self,
        kind: &'static str,
        target: u64,
        make_event: impl FnMut(u64) -> AppEvent,
    ) -> DirtyFlags {
        self.dispatch_bubbling_inner(kind, target, make_event).0
    }

    pub(crate) fn dispatch_bubbling_inner(
        &mut self,
        kind: &'static str,
        target: u64,
        make_event: impl FnMut(u64) -> AppEvent,
    ) -> (DirtyFlags, Option<u64>) {
        let path = self.ancestors_of(target);
        self.dispatch_bubbling_with_path(kind, target, path, make_event)
    }

    fn dispatch_bubbling_with_path(
        &mut self,
        kind: &'static str,
        target: u64,
        path: Vec<u64>,
        mut make_event: impl FnMut(u64) -> AppEvent,
    ) -> (DirtyFlags, Option<u64>) {
        let mut trace = BubbleTrace::new(kind, self.inspector.enabled());
        let mut flags = DirtyFlags::NONE;
        let mut stopped_at: Option<u64> = None;
        let mut hit_title_bar: Option<u64> = None;
        let mut hit_slot_shield = false;
        for node in path {
            trace.visit(node);
            if self.title_bar_bindings.contains_key(&node) {
                hit_title_bar = Some(node);
            }
            if self.title_bar_slot_shields.contains(&node) {
                hit_slot_shield = true;
            }
            self.ctx.event_target = Some(node);
            let outcome = self.dispatch_outcome(make_event(node));
            flags = flags.merge(outcome.dirty);
            if outcome.propagation == Propagation::Stop {
                trace.stop(node);
                stopped_at = Some(node);
                self.last_pointer_down_stopped = true;
                break;
            }
        }
        self.ctx.event_target = None;
        if stopped_at.is_none() && !hit_slot_shield {
            if let Some(tb_root) = hit_title_bar {
                if let Some(binding) = self.title_bar_bindings.get(&tb_root).copied() {
                    match make_event(tb_root) {
                        AppEvent::PointerDown {
                            button: PointerButton::Left,
                            click_count,
                            ..
                        } => {
                            if click_count >= 2 {
                                self.window_commands.push(WindowCommand::ToggleMaximize);
                            } else if !binding.software_drag {
                                self.window_commands.push(WindowCommand::StartDrag);
                            }
                        }
                        AppEvent::ContextMenu { pos, .. }
                            if target == tb_root || target == mix_key(tb_root, 1) =>
                        {
                            self.window_commands.push(WindowCommand::ShowSystemMenu {
                                pos: Some((pos.x, pos.y)),
                            });
                        }
                        AppEvent::Click { .. } => {
                            if target == binding.minimize_id {
                                self.window_commands.push(WindowCommand::Minimize);
                            } else if target == binding.maximize_id {
                                self.window_commands.push(WindowCommand::ToggleMaximize);
                            } else if target == binding.close_id {
                                self.window_commands.push(WindowCommand::RequestClose);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        trace.finish(&mut self.inspector);
        (flags, stopped_at)
    }

    pub(crate) fn sync_form_binding(&mut self, key: u64) -> bool {
        let has_form = self.form_bindings.contains(key);
        let has_slider_action = self.form_bindings.contains_slider_action(key);
        if !has_form && !has_slider_action {
            return false;
        }
        let mut applied = false;
        if has_slider_action {
            let mut store = self.widget_state.borrow_mut();
            if let Some(&val) = store.get::<f32>(key) {
                applied |= self.form_bindings.apply_slider_action(key, val, &mut store);
            }
        }
        if !has_form {
            return applied;
        }
        let maybe_val = {
            let store = self.widget_state.borrow();
            if let Some(st) = store.get::<unbound_widgets::TextEditState>(key) {
                Some(WidgetValue::Text(st.text().to_owned()))
            } else if let Some(st) = store.get::<unbound_widgets::SearchBoxState>(key) {
                Some(WidgetValue::Text(st.query().to_owned()))
            } else if let Some(&val) = store.get::<f32>(key) {
                Some(WidgetValue::Float(val))
            } else if let Some(&b) = store.get::<bool>(key) {
                Some(WidgetValue::Bool(b))
            } else if let Some(&cs) = store.get::<unbound_widgets::CheckState>(key) {
                Some(WidgetValue::Bool(
                    cs == unbound_widgets::CheckState::Checked,
                ))
            } else if let Some(tb) = store.get::<unbound_widgets::ToggleButtonState>(key) {
                Some(WidgetValue::Bool(tb.checked))
            } else if let Some(st) = store.get::<unbound_widgets::SelectState>(key) {
                st.selected.map(WidgetValue::Index)
            } else {
                None
            }
        };
        if let Some(val) = maybe_val {
            applied
                || self
                    .form_bindings
                    .apply(key, &mut *self.state as &mut dyn Any, &val)
        } else {
            applied
        }
    }

    fn reconcile_panel_stack_viewports(&mut self) -> bool {
        let active_keys: Vec<u64> = self.active_panel_stacks.borrow().clone();
        if active_keys.is_empty() {
            return false;
        }
        let store = self.widget_state.borrow();
        for stack_key in active_keys {
            let Some(ps) = store.get::<PanelStackRuntimeState>(stack_key) else {
                continue;
            };
            let Some(&node_id) = self.node_keys.get(&ps.scroll_key) else {
                continue;
            };
            let Some(data) = self.world.get(node_id) else {
                continue;
            };
            let actual_h = data.world_rect.height();
            let actual_w = data.world_rect.width();
            if actual_h.is_finite()
                && actual_h > 0.0
                && (actual_h - ps.last_layout_viewport_height).abs() > 0.5
            {
                return true;
            }
            if actual_w.is_finite()
                && actual_w > 0.0
                && (actual_w - ps.last_layout_stack_width).abs() > 0.5
            {
                return true;
            }
        }
        false
    }

    fn reconcile_adaptive_path_pickers(&mut self) -> bool {
        if self.registered_path_pickers.is_empty() {
            return false;
        }
        let mut needs_repass = false;
        let mut store = self.widget_state.borrow_mut();
        for &root_key in &self.registered_path_pickers {
            let Some(&node_id) = self.node_keys.get(&root_key) else {
                continue;
            };
            let Some(data) = self.world.get(node_id) else {
                continue;
            };
            let width = data.world_rect.width();
            if !width.is_finite() || width <= 0.0 {
                continue;
            }
            let st = store.entry::<crate::path_picker_dialog::PathPickerRuntimeState>(root_key);
            let prev_compact = st.compact;
            let next_compact = unbound_widgets::resolve_path_picker_compact(width, prev_compact);
            st.layout_initialized = true;
            if next_compact != prev_compact {
                st.compact = next_compact;
                needs_repass = true;
            }
        }
        needs_repass
    }

    fn collect_path_picker_drop_targets(&mut self) {
        let top_modal = self.overlays.top_modal_node();
        let mut collected = Vec::with_capacity(self.registered_path_pickers_meta.len());

        for meta in &self.registered_path_pickers_meta {
            if !meta.accepts_external_drop {
                continue;
            }
            let Some(rect) = self.runtime_widget_clipped_rect(meta.root_key) else {
                continue;
            };
            let overlay_layer = self
                .overlays
                .stack()
                .entries()
                .iter()
                .rev()
                .find(|entry| self.is_node_descendant_of_overlay(meta.root_key, entry.node))
                .map_or(PathPickerOverlayLayer::Flow, |entry| {
                    if entry.kind == unbound_widgets::overlay::OverlayKind::Modal {
                        PathPickerOverlayLayer::Modal {
                            overlay_key: entry.node,
                        }
                    } else {
                        PathPickerOverlayLayer::Overlay {
                            overlay_key: entry.node,
                            kind: entry.kind,
                        }
                    }
                });
            let blocked_by_modal = top_modal.is_some_and(|modal_key| {
                !self.is_node_descendant_of_overlay(meta.root_key, modal_key)
            });
            collected.push(PathPickerDropTargetInfo {
                root_key: meta.root_key,
                input_key: meta.input_key,
                rect,
                z: meta.z,
                mode: meta.mode,
                accept_extensions: meta.accept_extensions.clone(),
                overlay_layer,
                blocked_by_modal,
                labels: meta.labels.clone(),
            });
        }

        self.path_picker_drop_targets = collected.clone();
        self.path_picker_drop_targets_handle.update(collected);
    }

    fn commit_text_input(&mut self, input_key: u64, force: bool) -> bool {
        let current = {
            let store = self.widget_state.borrow();
            store
                .get::<unbound_widgets::TextEditState>(input_key)
                .map(|st| st.text().to_owned())
        };
        let Some(current) = current else {
            return false;
        };

        if let Some(&root_key) = self.path_picker_inputs.get(&input_key) {
            let normalized = unbound_widgets::normalize_path_input(&current);
            let mut mutated = false;
            if normalized != current {
                if let Some(st) = self
                    .widget_state
                    .borrow_mut()
                    .get_mut::<unbound_widgets::TextEditState>(input_key)
                {
                    st.set_text(&normalized);
                }
                let _ = self.sync_form_binding(input_key);
                mutated = true;
            }
            let should_commit = {
                let mut store = self.widget_state.borrow_mut();
                let runtime_state =
                    store.entry::<crate::path_picker_dialog::PathPickerRuntimeState>(root_key);
                let changed = runtime_state.last_committed.as_deref() != Some(normalized.as_str());
                if force || changed {
                    runtime_state.last_committed = Some(normalized.clone());
                    true
                } else {
                    false
                }
            };
            if should_commit {
                let val = WidgetValue::Text(normalized);
                if self.form_bindings.apply_commit(
                    input_key,
                    &mut *self.state as &mut dyn Any,
                    &val,
                ) {
                    mutated = true;
                }
            }
            return mutated;
        }

        if !self.form_bindings.contains_commit(input_key) {
            return false;
        }
        let changed = self
            .text_input_last_committed
            .get(&input_key)
            .is_none_or(|prev| prev != &current);
        if !force && !changed {
            return false;
        }
        self.text_input_last_committed
            .insert(input_key, current.clone());
        self.form_bindings.apply_commit(
            input_key,
            &mut *self.state as &mut dyn Any,
            &WidgetValue::Text(current),
        )
    }

    fn trigger_managed_path_picker_browse(&mut self, browse_key: u64) -> bool {
        let Some(binding) = self.managed_path_pickers.get(&browse_key).cloned() else {
            return false;
        };
        if binding.disabled {
            return false;
        }
        if self.in_flight_path_pickers.contains_key(&binding.root_key) {
            return true;
        }
        self.in_flight_path_pickers
            .insert(binding.root_key, binding.options.append_subdir.clone());

        let current_text = self
            .widget_state
            .borrow()
            .get::<unbound_widgets::TextEditState>(binding.input_key)
            .map(|st| st.text().to_owned())
            .unwrap_or_default();
        let mut config = binding.options.config.clone();
        config.initial_dir = crate::path_picker_dialog::resolve_dialog_initial_dir(
            binding.mode,
            &current_text,
            config.initial_dir.as_deref(),
        );

        let Some(sender) = self.ctx.event_sender() else {
            self.in_flight_path_pickers.remove(&binding.root_key);
            return false;
        };
        let root_key = binding.root_key;
        let finish = move |path: Option<std::path::PathBuf>| {
            let _ = sender.send(AppEvent::PathPickerDialogCompleted {
                key: root_key,
                path,
            });
        };

        match binding.mode {
            unbound_widgets::PathPickerMode::Directory => {
                unbound_platform::pick_folder_async(config, finish);
            }
            unbound_widgets::PathPickerMode::File => {
                unbound_platform::open_file_async(config, finish);
            }
            unbound_widgets::PathPickerMode::SaveFile => {
                unbound_platform::save_file_async(config, finish);
            }
        }
        true
    }

    pub fn request_path_completion(
        &mut self,
        root_key: u64,
        query: impl Into<String>,
        mode: unbound_widgets::PathPickerMode,
        accept_extensions: Vec<String>,
    ) -> Option<u64> {
        let sender = self.ctx.event_sender()?;
        let completer = self.path_completer.get_or_insert_with(|| {
            crate::path_completion::AsyncPathCompleter::with_callback(move |res| {
                let _ = sender.send(AppEvent::PathCompletionReady {
                    key: res.key,
                    query_seq: res.query_seq,
                    query: res.query,
                    suggestions: res.suggestions,
                });
            })
        });
        let seq = completer.request(root_key, query, mode, accept_extensions);
        Some(seq)
    }

    #[must_use]
    pub fn path_completion_suggestions(&self, root_key: u64) -> &[String] {
        self.path_completion_cache
            .get(&root_key)
            .map_or(&[], |(_, _, suggestions)| suggestions.as_slice())
    }

    fn persist_path_picker_history(&mut self, root_key: u64, dropdown_key: u64) {
        let browse_key = unbound_widgets::PathPickerDesc::browse_key(root_key);
        let Some(persist_key) = self
            .managed_path_pickers
            .get(&browse_key)
            .and_then(|b| b.history_persist_key.clone())
        else {
            return;
        };
        let entries: Vec<String> = self
            .widget_state
            .borrow()
            .get::<unbound_widgets::PathPickerCompletionState>(dropdown_key)
            .map(|comp| {
                comp.search
                    .history
                    .iter()
                    .map(|e| e.query.clone())
                    .collect()
            })
            .unwrap_or_default();
        if entries.is_empty() {
            self.path_picker_persisted_history.remove(&persist_key);
        } else {
            self.path_picker_persisted_history
                .insert(persist_key, entries);
        }
    }

    fn drain_path_picker_completion_events(&mut self, root_key: u64, input_key: u64) -> bool {
        let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(root_key);
        let events = {
            let mut store = self.widget_state.borrow_mut();
            let Some(comp) =
                store.get_mut::<unbound_widgets::PathPickerCompletionState>(dropdown_key)
            else {
                return false;
            };
            comp.drain_events()
        };
        if events.is_empty() {
            return false;
        }
        let browse_key = unbound_widgets::PathPickerDesc::browse_key(root_key);
        let layer_key = unbound_widgets::PathPickerDesc::dropdown_overlay_key(root_key);
        let mut changed = false;
        for evt in events {
            match evt {
                unbound_widgets::PathPickerCompletionEvent::RequestCompletion(query) => {
                    if let Some(binding) = self.managed_path_pickers.get(&browse_key).cloned()
                        && binding.fs_completion
                        && !binding.disabled
                    {
                        let _ = self.request_path_completion(
                            root_key,
                            query,
                            binding.mode,
                            binding.accept_extensions,
                        );
                    }
                    changed = true;
                }
                unbound_widgets::PathPickerCompletionEvent::TextUpdated(text) => {
                    self.ctx.set_text_input_value(input_key, text);
                    let _ = self.sync_form_binding(input_key);
                    self.force_rebuild = true;
                    changed = true;
                }
                unbound_widgets::PathPickerCompletionEvent::Committed(raw_path) => {
                    let final_path = unbound_widgets::normalize_path_input(&raw_path);
                    self.ctx.set_text_input_value(input_key, final_path.clone());
                    {
                        let mut store = self.widget_state.borrow_mut();
                        let runtime_state = store
                            .entry::<crate::path_picker_dialog::PathPickerRuntimeState>(root_key);
                        runtime_state.last_committed = Some(final_path.clone());
                    }
                    self.persist_path_picker_history(root_key, dropdown_key);
                    let _ = self.sync_form_binding(input_key);
                    let _ = self.form_bindings.apply_commit(
                        input_key,
                        &mut *self.state as &mut dyn Any,
                        &WidgetValue::Text(final_path),
                    );
                    self.force_rebuild = true;
                    changed = true;
                }
                unbound_widgets::PathPickerCompletionEvent::HistoryDeleted(_)
                | unbound_widgets::PathPickerCompletionEvent::HistoryCleared(_)
                | unbound_widgets::PathPickerCompletionEvent::HistoryRestored(_) => {
                    self.persist_path_picker_history(root_key, dropdown_key);
                    self.force_rebuild = true;
                    changed = true;
                }
                unbound_widgets::PathPickerCompletionEvent::FocusBrowseButton => {
                    let _ = self.overlays.close(
                        layer_key,
                        &mut self.focus,
                        self.collector.focus_tree(),
                    );
                    self.sync_overlay_context();
                    self.ctx.request_focus = Some((browse_key, FocusCause::Keyboard));
                    changed = true;
                }
                unbound_widgets::PathPickerCompletionEvent::DropdownToggled(open) => {
                    if !open {
                        let _ = self.overlays.close(
                            layer_key,
                            &mut self.focus,
                            self.collector.focus_tree(),
                        );
                        self.sync_overlay_context();
                    }
                    self.force_rebuild = true;
                    changed = true;
                }
                unbound_widgets::PathPickerCompletionEvent::EscapePassthrough => {}
            }
        }
        changed
    }

    fn on_path_picker_text_changed(&mut self, input_key: u64) {
        let Some(&root_key) = self.path_picker_inputs.get(&input_key) else {
            return;
        };
        let Some(desc) = self.path_picker_descs.get(&root_key).cloned() else {
            return;
        };
        let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(root_key);
        let new_text = self
            .widget_state
            .borrow()
            .get::<unbound_widgets::TextEditState>(input_key)
            .map_or_else(String::new, |st| st.text().to_owned());
        {
            let mut store = self.widget_state.borrow_mut();
            let comp = store.entry::<unbound_widgets::PathPickerCompletionState>(dropdown_key);
            comp.on_text_changed(&desc, &new_text);
        }
        let _ = self.drain_path_picker_completion_events(root_key, input_key);
        self.force_rebuild = true;
    }

    pub(crate) fn try_handle_path_picker_completion_key(
        &mut self,
        input_key: u64,
        key: AppKey,
        modifiers: Modifiers,
    ) -> bool {
        let Some(&root_key) = self.path_picker_inputs.get(&input_key) else {
            return false;
        };
        let Some(key_name) = key.chord_name() else {
            return false;
        };
        if !matches!(
            key_name,
            "Escape" | "ArrowDown" | "ArrowUp" | "Tab" | "ArrowRight" | "Delete" | "Enter"
        ) {
            return false;
        }
        let Some(desc) = self.path_picker_descs.get(&root_key).cloned() else {
            return false;
        };
        if desc.disabled {
            return false;
        }
        let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(root_key);
        let consumed = {
            let mut store = self.widget_state.borrow_mut();
            let (current_text, cursor_at_end) = store
                .get::<unbound_widgets::TextEditState>(input_key)
                .map_or_else(
                    || (desc.value.clone(), true),
                    |st| (st.text().to_owned(), st.cursor() >= st.text().len()),
                );
            let comp = store.entry::<unbound_widgets::PathPickerCompletionState>(dropdown_key);
            comp.search.edit.set_text(&current_text);
            comp.handle_key(
                &desc,
                key_name,
                modifiers.shift,
                modifiers.ctrl,
                modifiers.alt,
                modifiers.meta,
                cursor_at_end,
            )
        };
        let _ = self.drain_path_picker_completion_events(root_key, input_key);
        if consumed {
            self.force_rebuild = true;
        }
        consumed
    }

    fn resolve_tab_sub_hit(&self, node: u64) -> Option<(u64, TabSubHit)> {
        let owner = *self.hit_owners.get(&node)?;
        let (_, widget) = self.mounted_widgets.get(&owner)?;
        let tabs_desc = widget
            .as_any()
            .downcast_ref::<unbound_widgets::TabsDesc>()?;
        if node == unbound_widgets::tab_add_node(owner) {
            return Some((owner, TabSubHit::Add));
        }
        if node == unbound_widgets::tab_add_dropdown_node(owner) {
            return Some((owner, TabSubHit::AddDropdown));
        }
        if node == unbound_widgets::tab_list_dropdown_node(owner) {
            return Some((owner, TabSubHit::TabListDropdown));
        }
        if node == unbound_widgets::tab_scroll_left_node(owner) {
            return Some((owner, TabSubHit::ScrollLeft));
        }
        if node == unbound_widgets::tab_scroll_right_node(owner) {
            return Some((owner, TabSubHit::ScrollRight));
        }
        for action in &tabs_desc.leading_actions {
            if let unbound_widgets::TabStripAction::IconButton { id, disabled, .. } = action
                && !*disabled
                && node == unbound_widgets::tab_leading_action_node(owner, *id)
            {
                return Some((owner, TabSubHit::Action(*id)));
            }
        }
        for action in &tabs_desc.trailing_actions {
            if let unbound_widgets::TabStripAction::IconButton { id, disabled, .. } = action
                && !*disabled
                && node == unbound_widgets::tab_trailing_action_node(owner, *id)
            {
                return Some((owner, TabSubHit::Action(*id)));
            }
        }
        for (idx, item) in tabs_desc.items.iter().enumerate() {
            if node == unbound_widgets::tab_close_node(owner, idx) {
                return Some((
                    owner,
                    TabSubHit::Close(TabHitTarget {
                        index: idx,
                        id: item.id,
                    }),
                ));
            }
            if node == unbound_widgets::tab_item_node(owner, idx) {
                return Some((
                    owner,
                    TabSubHit::Item {
                        target: TabHitTarget {
                            index: idx,
                            id: item.id,
                        },
                        closable: tabs_desc.closable && item.closable && !item.pinned,
                    },
                ));
            }
        }
        None
    }

    fn resolve_tab_context_target(&self, node: u64) -> Option<(u64, TabHitTarget)> {
        match self.resolve_tab_sub_hit(node)? {
            (tabs_key, TabSubHit::Item { target, .. }) | (tabs_key, TabSubHit::Close(target)) => {
                Some((tabs_key, target))
            }
            _ => None,
        }
    }

    fn dispatch_lazy_submenu_opening(
        &mut self,
        owner_key: u64,
        session: unbound_widgets::SessionToken,
        item_id: unbound_widgets::MenuItemId,
    ) -> DirtyFlags {
        let entry = self
            .context_menu_lazy_dispatched
            .entry(owner_key)
            .or_insert_with(|| (session, FxHashSet::default()));
        if entry.0 != session {
            entry.0 = session;
            entry.1.clear();
        }
        if !entry.1.insert(item_id.clone()) {
            return DirtyFlags::NONE;
        }
        self.dispatch(AppEvent::ContextMenuSubmenuOpening { session, item_id })
    }

    fn take_widget_pending_clipboard_copy(
        widget: &dyn ErasedUiWidget,
        owner_key: u64,
        store: &mut WidgetStateStore,
    ) -> Option<String> {
        let any = widget.as_any();
        if any.is::<unbound_widgets::ReadOnlyInputDesc>() {
            store
                .get_mut::<unbound_widgets::ReadOnlyInputState>(owner_key)
                .and_then(unbound_widgets::ReadOnlyInputState::take_pending_clipboard_copy)
        } else if any.is::<unbound_widgets::SelectableTextDesc>() {
            store
                .get_mut::<unbound_widgets::SelectableTextState>(owner_key)
                .and_then(unbound_widgets::SelectableTextState::take_pending_clipboard_copy)
        } else if any.is::<unbound_widgets::AlertDesc>()
            || any.is::<unbound_widgets::ToastEntry>()
            || any.is::<unbound_widgets::BannerDesc>()
        {
            store
                .get_mut::<unbound_widgets::NoticeCopyState>(owner_key)
                .and_then(unbound_widgets::NoticeCopyState::take_pending_clipboard_copy)
        } else if any.is::<unbound_widgets::notice::NoticeEntry>()
            || any.is::<crate::notice_host::ManagedNoticeCardWidget>()
        {
            store
                .get_mut::<unbound_widgets::notice::NoticeWidgetState>(owner_key)
                .and_then(|st| st.copy_state.take_pending_clipboard_copy())
        } else {
            None
        }
    }

    pub(crate) fn selectable_widget_info(&self, owner_key: u64) -> Option<(String, bool)> {
        let (_, widget) = self.mounted_widgets.get(&owner_key)?;
        let any = widget.as_any();
        let store = self.widget_state.borrow();
        if let Some(desc) = any.downcast_ref::<unbound_widgets::SelectableTextDesc>() {
            let has_sel = store
                .get::<unbound_widgets::SelectableTextState>(owner_key)
                .is_some_and(unbound_widgets::SelectableTextState::has_selection);
            Some((desc.text.clone(), has_sel))
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::AlertDesc>() {
            let has_sel = store
                .get::<unbound_widgets::NoticeCopyState>(owner_key)
                .is_some_and(unbound_widgets::NoticeCopyState::has_selection);
            Some((desc.copy_text(), has_sel))
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::ToastEntry>() {
            let has_sel = store
                .get::<unbound_widgets::NoticeCopyState>(owner_key)
                .is_some_and(unbound_widgets::NoticeCopyState::has_selection);
            Some((desc.copy_text(), has_sel))
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::BannerDesc>() {
            let has_sel = store
                .get::<unbound_widgets::NoticeCopyState>(owner_key)
                .is_some_and(unbound_widgets::NoticeCopyState::has_selection);
            Some((desc.copy_text(), has_sel))
        } else if let Some(entry) = any
            .downcast_ref::<unbound_widgets::notice::NoticeEntry>()
            .or_else(|| {
                any.downcast_ref::<crate::notice_host::ManagedNoticeCardWidget>()
                    .map(crate::notice_host::ManagedNoticeCardWidget::entry)
            })
        {
            if !entry.copyable {
                return None;
            }
            let has_sel = store
                .get::<unbound_widgets::notice::NoticeWidgetState>(owner_key)
                .is_some_and(|st| st.copy_state.has_selection());
            Some((unbound_widgets::notice::notice_copy_text(entry), has_sel))
        } else {
            None
        }
    }

    fn selectable_widget_copy(&mut self, owner_key: u64) -> Option<String> {
        let (_, widget) = self.mounted_widgets.get(&owner_key).cloned()?;
        let any = widget.as_any();
        let store = self.widget_state.borrow();
        let payload = if let Some(desc) = any.downcast_ref::<unbound_widgets::SelectableTextDesc>()
        {
            store
                .get::<unbound_widgets::SelectableTextState>(owner_key)
                .and_then(|st| st.selection().selected_text(&desc.text))
                .map(str::to_owned)
                .unwrap_or_else(|| desc.text.clone())
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::AlertDesc>() {
            let full = desc.copy_text();
            store
                .get::<unbound_widgets::NoticeCopyState>(owner_key)
                .and_then(|st| st.selected_text(&full))
                .map(str::to_owned)
                .unwrap_or(full)
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::ToastEntry>() {
            let full = desc.copy_text();
            store
                .get::<unbound_widgets::NoticeCopyState>(owner_key)
                .and_then(|st| st.selected_text(&full))
                .map(str::to_owned)
                .unwrap_or(full)
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::BannerDesc>() {
            let full = desc.copy_text();
            store
                .get::<unbound_widgets::NoticeCopyState>(owner_key)
                .and_then(|st| st.selected_text(&full))
                .map(str::to_owned)
                .unwrap_or(full)
        } else {
            let entry = any
                .downcast_ref::<unbound_widgets::notice::NoticeEntry>()
                .or_else(|| {
                    any.downcast_ref::<crate::notice_host::ManagedNoticeCardWidget>()
                        .map(crate::notice_host::ManagedNoticeCardWidget::entry)
                })?;
            if !entry.copyable {
                return None;
            }
            let full = unbound_widgets::notice::notice_copy_text(entry);
            store
                .get::<unbound_widgets::notice::NoticeWidgetState>(owner_key)
                .and_then(|st| st.copy_state.selected_text(&full))
                .map(str::to_owned)
                .unwrap_or(full)
        };
        drop(store);
        if payload.is_empty() {
            return None;
        }
        self.ctx.clipboard_set(&payload);
        Some(payload)
    }

    fn selectable_widget_select_all(&mut self, owner_key: u64) -> bool {
        let Some((_, widget)) = self.mounted_widgets.get(&owner_key).cloned() else {
            return false;
        };
        let any = widget.as_any();
        let mut store = self.widget_state.borrow_mut();
        let changed = if let Some(desc) = any.downcast_ref::<unbound_widgets::SelectableTextDesc>()
        {
            let st = store.entry::<unbound_widgets::SelectableTextState>(owner_key);
            st.sync_text(&desc.text);
            st.select_all()
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::AlertDesc>() {
            store
                .entry::<unbound_widgets::NoticeCopyState>(owner_key)
                .select_all(&desc.copy_text())
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::ToastEntry>() {
            store
                .entry::<unbound_widgets::NoticeCopyState>(owner_key)
                .select_all(&desc.copy_text())
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::BannerDesc>() {
            store
                .entry::<unbound_widgets::NoticeCopyState>(owner_key)
                .select_all(&desc.copy_text())
        } else if let Some(entry) = any
            .downcast_ref::<unbound_widgets::notice::NoticeEntry>()
            .or_else(|| {
                any.downcast_ref::<crate::notice_host::ManagedNoticeCardWidget>()
                    .map(crate::notice_host::ManagedNoticeCardWidget::entry)
            })
        {
            if !entry.copyable {
                false
            } else {
                store
                    .entry::<unbound_widgets::notice::NoticeWidgetState>(owner_key)
                    .copy_state
                    .select_all(&unbound_widgets::notice::notice_copy_text(entry))
            }
        } else {
            false
        };
        drop(store);
        let focus_fid = FocusId::new(owner_key);
        let tree = self.collector.focus_tree();
        if tree.is_focusable(focus_fid) {
            let changed = self
                .focus
                .request_focus_in_tree(tree, focus_fid, FocusCause::Pointer);
            self.sync_focus_context();
            if let Some(fc) = changed {
                let _ = self.emit_focus_changed(fc);
            }
        }
        changed
    }

    #[must_use]
    pub fn widget_has_active_text_selection(&self, key: u64) -> bool {
        self.selectable_widget_info(key)
            .is_some_and(|(_, has_sel)| has_sel)
    }

    #[must_use]
    pub fn widget_selected_text(&self, key: u64) -> Option<String> {
        let (_, widget) = self.mounted_widgets.get(&key)?;
        let any = widget.as_any();
        let store = self.widget_state.borrow();
        if let Some(desc) = any.downcast_ref::<unbound_widgets::SelectableTextDesc>() {
            store
                .get::<unbound_widgets::SelectableTextState>(key)
                .and_then(|st| st.selection().selected_text(&desc.text))
                .map(str::to_owned)
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::AlertDesc>() {
            let full = desc.copy_text();
            store
                .get::<unbound_widgets::NoticeCopyState>(key)
                .and_then(|st| st.selected_text(&full))
                .map(str::to_owned)
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::ToastEntry>() {
            let full = desc.copy_text();
            store
                .get::<unbound_widgets::NoticeCopyState>(key)
                .and_then(|st| st.selected_text(&full))
                .map(str::to_owned)
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::BannerDesc>() {
            let full = desc.copy_text();
            store
                .get::<unbound_widgets::NoticeCopyState>(key)
                .and_then(|st| st.selected_text(&full))
                .map(str::to_owned)
        } else if let Some(entry) = any
            .downcast_ref::<unbound_widgets::notice::NoticeEntry>()
            .or_else(|| {
                any.downcast_ref::<crate::notice_host::ManagedNoticeCardWidget>()
                    .map(crate::notice_host::ManagedNoticeCardWidget::entry)
            })
        {
            if !entry.copyable {
                return None;
            }
            let full = unbound_widgets::notice::notice_copy_text(entry);
            store
                .get::<unbound_widgets::notice::NoticeWidgetState>(key)
                .and_then(|st| st.copy_state.selected_text(&full))
                .map(str::to_owned)
        } else {
            None
        }
    }

    fn is_widget_copy_blocked(&self, key: u64) -> bool {
        if let Some((_, widget)) = self.mounted_widgets.get(&key) {
            let any = widget.as_any();
            if any
                .downcast_ref::<unbound_widgets::TextInputDesc>()
                .is_some_and(|desc| desc.password)
            {
                return true;
            }
            if any
                .downcast_ref::<unbound_widgets::notice::NoticeEntry>()
                .or_else(|| {
                    any.downcast_ref::<crate::notice_host::ManagedNoticeCardWidget>()
                        .map(crate::notice_host::ManagedNoticeCardWidget::entry)
                })
                .is_some_and(|entry| !entry.copyable)
            {
                return true;
            }
        }
        if let Some(rect) = self.widget_rect(key) {
            if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
                return true;
            }
        }
        if let Some(node) = self.semantics().get(key) {
            if text_copy_fallback::is_sensitive_a11y_node(node) {
                return true;
            }
        }
        false
    }

    #[must_use]
    pub fn last_frame_text_arena(&self) -> &text_copy_fallback::FrameTextArena {
        &self.last_frame_text_arena
    }

    fn activate_builtin_text_menu_item(&mut self, menu: &BuiltinTextContextMenu, item_id: &str) {
        match item_id {
            BUILTIN_CUT_TEXT_MENU_ID
                if menu.mode == text_copy_fallback::BuiltinTextContextMenuMode::Editable =>
            {
                let _ = self.try_dispatch_command_to_mounted_widget(
                    menu.target_key,
                    &CommandId::new(unbound_input::builtin_commands::TEXT_CUT),
                    unbound_input::TriggerPhase::Press,
                );
            }
            BUILTIN_COPY_TEXT_MENU_ID => match menu.mode {
                text_copy_fallback::BuiltinTextContextMenuMode::Editable => {
                    let _ = self.try_dispatch_command_to_mounted_widget(
                        menu.target_key,
                        &CommandId::new(unbound_input::builtin_commands::TEXT_COPY),
                        unbound_input::TriggerPhase::Press,
                    );
                }
                text_copy_fallback::BuiltinTextContextMenuMode::Selectable => {
                    let _ = self.selectable_widget_copy(menu.target_key);
                }
                text_copy_fallback::BuiltinTextContextMenuMode::CopyOnly => {
                    if let Some(payload) = menu.copy_payload.as_deref() {
                        self.ctx.clipboard_set(payload);
                    }
                }
                text_copy_fallback::BuiltinTextContextMenuMode::SystemOnly => {}
            },
            BUILTIN_PASTE_TEXT_MENU_ID
                if menu.mode == text_copy_fallback::BuiltinTextContextMenuMode::Editable =>
            {
                let _ = self.try_dispatch_command_to_mounted_widget(
                    menu.target_key,
                    &CommandId::new(unbound_input::builtin_commands::TEXT_PASTE),
                    unbound_input::TriggerPhase::Press,
                );
            }
            BUILTIN_SELECT_ALL_MENU_ID => match menu.mode {
                text_copy_fallback::BuiltinTextContextMenuMode::Editable => {
                    let _ = self.try_dispatch_command_to_mounted_widget(
                        menu.target_key,
                        &CommandId::new(unbound_input::builtin_commands::TEXT_SELECT_ALL),
                        unbound_input::TriggerPhase::Press,
                    );
                }
                text_copy_fallback::BuiltinTextContextMenuMode::Selectable => {
                    let _ = self.selectable_widget_select_all(menu.target_key);
                }
                text_copy_fallback::BuiltinTextContextMenuMode::CopyOnly
                | text_copy_fallback::BuiltinTextContextMenuMode::SystemOnly => {}
            },
            unbound_devtools::BUILTIN_COPY_SCREENSHOT_MENU_ID => {
                let origin = self.last_right_click_pos.unwrap_or(menu.anchor);
                let _ = self.request_context_menu_screenshot_at(origin);
            }
            unbound_devtools::DEVTOOLS_INSPECT_CONTEXT_MENU_ID => {
                let origin = self.last_right_click_pos.unwrap_or(menu.anchor);
                let _ = self.inspect_at(origin);
            }
            _ => {}
        }
    }

    fn resolve_mounted_widget_key(&self, key: u64) -> Option<u64> {
        self.resolve_mounted_widget_route(key)
            .map(|route| route.host_key)
    }

    pub(crate) fn dispatch_outcome(&mut self, event: AppEvent) -> EventOutcome {
        crate::crash::GLOBAL_FLIGHT_RECORDER.set_phase(crate::crash::FlightFramePhase::Event);
        self.ctx.modifiers = self.current_modifiers;
        self.ctx.pointer_propagation_stopped = false;
        let mut widget_dirty = DirtyFlags::NONE;
        let mut widget_consumed = false;
        let mut widget_gesture_absorbed = false;
        let mut ime_absorbed = false;
        let mut nav_context_menu_absorbed = false;
        let mut select_disabled_absorbed = false;
        let mut select_committed_stop_propagation = false;
        let mut ime_commit_notify: Option<String> = None;
        let mut pending_widget_intent: Option<(u64, Option<u64>, unbound_widgets::WidgetIntent)> =
            None;
        match &event {
            AppEvent::NodePointerEnter { node, .. } => {
                if self
                    .icon_motions
                    .on_node_pointer_enter(*node, self.ctx.motion_policy)
                {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
            }
            AppEvent::NodePointerLeave { node } => {
                if self
                    .icon_motions
                    .on_node_pointer_leave(*node, self.ctx.motion_policy)
                {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
            }
            AppEvent::PointerMove { pos, hovered } => {
                let current_widget = (*hovered)
                    .and_then(|key| self.resolve_mounted_widget_key(key))
                    .filter(|key| {
                        self.mounted_widgets.get(key).is_some_and(|(_, widget)| {
                            !widget.as_any().is::<unbound_widgets::TabsDesc>()
                        })
                    });

                if let Some(prev_key) = self.last_hovered_widget {
                    if Some(prev_key) != current_widget {
                        if let Some((prev_rect, prev_widget)) =
                            self.mounted_widgets.get(&prev_key).cloned()
                        {
                            if !prev_widget.as_any().is::<unbound_widgets::TabsDesc>() {
                                let leave_pos = if prev_rect.contains_point(*pos) {
                                    Vec2::new(prev_rect.origin.x - 1.0, prev_rect.origin.y - 1.0)
                                } else {
                                    *pos
                                };
                                let w_evt = unbound_widgets::WidgetInputEvent::PointerMove {
                                    pos: leave_pos,
                                };
                                let mut store = self.widget_state.borrow_mut();
                                let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(prev_key)
                                    .with_now_ms((self.time.max(0.0) * 1000.0).round() as u64)
                                    .with_modifiers(self.current_pointer_modifiers());
                                let changed = prev_widget
                                    .reduce_erased(
                                        prev_key,
                                        prev_rect,
                                        &w_evt,
                                        &reduce_ctx,
                                        &mut store,
                                    )
                                    .is_consumed();
                                drop(store);
                                if changed {
                                    if self.sync_form_binding(prev_key) {
                                        widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                    } else {
                                        widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                                    }
                                }
                            }
                        }
                    }
                }
                self.last_hovered_widget = current_widget;

                if let Some(target_key) = current_widget {
                    if let Some((rect, widget)) = self.mounted_widgets.get(&target_key).cloned() {
                        let w_evt = unbound_widgets::WidgetInputEvent::PointerMove { pos: *pos };
                        let mut store = self.widget_state.borrow_mut();
                        let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(target_key)
                            .with_now_ms((self.time.max(0.0) * 1000.0).round() as u64)
                            .with_modifiers(self.current_pointer_modifiers());
                        let changed = widget
                            .reduce_erased(target_key, rect, &w_evt, &reduce_ctx, &mut store)
                            .is_consumed();
                        drop(store);
                        if changed {
                            if self.sync_form_binding(target_key) {
                                widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            } else {
                                widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                            }
                        }
                    }
                }
            }
            AppEvent::Click { node, .. } => match self.handle_select_option_click(*node) {
                SelectOptionClickOutcome::Committed => {
                    widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                    select_committed_stop_propagation = true;
                }
                SelectOptionClickOutcome::BlockedDisabled => {
                    widget_consumed = true;
                    select_disabled_absorbed = true;
                }
                SelectOptionClickOutcome::NotHandled => {
                    if self.handle_path_picker_dropdown_click(*node)
                        || self.trigger_managed_path_picker_browse(*node)
                        || self
                            .resolve_mounted_widget_key(*node)
                            .and_then(|owner| self.mounted_widgets.get(&owner))
                            .is_some_and(|(_, widget)| {
                                widget.as_any().is::<unbound_widgets::SelectDesc>()
                            })
                    {
                        widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                        widget_consumed = true;
                    }
                }
            },
            AppEvent::PathPickerDialogCompleted { key, path } => {
                let append_subdir = self.in_flight_path_pickers.remove(key).flatten();
                let browse_key = unbound_widgets::PathPickerDesc::browse_key(*key);
                let input_key = unbound_widgets::PathPickerDesc::input_key(*key);
                self.ctx.request_focus = Some((browse_key, FocusCause::Programmatic));
                if let Some(selected) = path {
                    let raw = selected.to_string_lossy();
                    let mut final_path = unbound_widgets::normalize_path_input(&raw);
                    if let Some(subdir) = append_subdir {
                        final_path =
                            unbound_widgets::append_subdir_if_missing(&final_path, &subdir);
                    }
                    self.ctx.set_text_input_value(input_key, final_path.clone());
                    let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(*key);
                    {
                        let mut store = self.widget_state.borrow_mut();
                        let runtime_state =
                            store.entry::<crate::path_picker_dialog::PathPickerRuntimeState>(*key);
                        runtime_state.last_committed = Some(final_path.clone());
                        let comp =
                            store.entry::<unbound_widgets::PathPickerCompletionState>(dropdown_key);
                        let record_history = self
                            .path_picker_descs
                            .get(key)
                            .is_none_or(|d| d.record_history);
                        if record_history {
                            if let Some(desc) = self.path_picker_descs.get(key) {
                                comp.push_history(desc, final_path.clone());
                            } else {
                                comp.search
                                    .push_history(final_path.clone(), final_path.clone());
                            }
                        }
                    }
                    self.persist_path_picker_history(*key, dropdown_key);
                    let _ = self.sync_form_binding(input_key);
                    let _ = self.form_bindings.apply_commit(
                        input_key,
                        &mut *self.state as &mut dyn Any,
                        &WidgetValue::Text(final_path),
                    );
                    widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                } else {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
            }
            AppEvent::PathCompletionReady {
                key,
                query_seq,
                query,
                suggestions,
            } => {
                let is_fresh = self
                    .path_completion_cache
                    .get(key)
                    .is_none_or(|(prev_seq, _, _)| *query_seq >= *prev_seq);
                if is_fresh {
                    self.path_completion_cache
                        .insert(*key, (*query_seq, query.clone(), suggestions.clone()));
                    let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(*key);
                    let updated_desc = self.path_picker_descs.get_mut(key).map(|desc| {
                        desc.completion_suggestions = suggestions.clone();
                        desc.clone()
                    });
                    let mut store = self.widget_state.borrow_mut();
                    let comp =
                        store.entry::<unbound_widgets::PathPickerCompletionState>(dropdown_key);
                    comp.search.query_seq = comp.search.query_seq.max(*query_seq);
                    if let Some(desc) = updated_desc.as_ref() {
                        comp.on_completions_updated(desc);
                    } else if !suggestions.is_empty() && comp.search.focused {
                        comp.dropdown_open = true;
                    }
                    self.force_rebuild = true;
                    widget_dirty = widget_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
            }
            AppEvent::PointerDown {
                target: None,
                button,
                ..
            } if !matches!(*button, PointerButton::Back | PointerButton::Forward) => {
                if self.clear_pressed_key_session() {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
                if self.focus.active_modal_scope().is_none() && self.focus.focused().is_some() {
                    let changed = self.focus.blur();
                    self.sync_focus_context();
                    if let Some(fc) = changed {
                        widget_dirty = widget_dirty.merge(self.emit_focus_changed(fc));
                    }
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                } else if self.focus.visual_active() {
                    let changed = self.focus.focused().and_then(|cur| {
                        let tree = self.collector.focus_tree();
                        self.focus
                            .request_focus_in_tree(tree, cur, FocusCause::Pointer)
                    });
                    self.sync_focus_context();
                    if let Some(fc) = changed {
                        widget_dirty = widget_dirty.merge(self.emit_focus_changed(fc));
                    }
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
            }
            AppEvent::PointerDown {
                pos,
                target: Some(target_key),
                button,
                click_count,
            } if !matches!(*button, PointerButton::Back | PointerButton::Forward) => {
                if self
                    .icon_motions
                    .on_node_press(*target_key, self.ctx.motion_policy)
                {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
                if self.clear_pressed_key_session() {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
                let focus_target = self
                    .resolve_mounted_widget_key(*target_key)
                    .filter(|owner| {
                        *owner != *target_key
                            && self.mounted_widgets.get(owner).is_some_and(|(_, w)| {
                                w.as_any().is::<unbound_widgets::SearchBoxDesc>()
                            })
                    })
                    .unwrap_or(*target_key);
                let focus_fid = FocusId::new(focus_target);
                let in_toast_overlay = self.is_node_in_toast_overlay(*target_key);
                let tree = self.collector.focus_tree();
                let blocked_by_modal_trap = self.focus.active_modal_scope().is_some()
                    && !self.focus.is_allowed_by_trap(tree, focus_fid);
                if !in_toast_overlay {
                    if tree.is_focusable(focus_fid) {
                        if !blocked_by_modal_trap {
                            let prev_visual = self.focus.visual_active();
                            let changed = self.focus.request_focus_in_tree(
                                tree,
                                focus_fid,
                                FocusCause::Pointer,
                            );
                            if changed.is_some() || self.focus.visual_active() != prev_visual {
                                self.sync_focus_context();
                                widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                            }
                            if let Some(fc) = changed {
                                widget_dirty = widget_dirty.merge(self.emit_focus_changed(fc));
                            }
                        }
                    } else {
                        let focusable_ancestor = self
                            .ancestors_of(*target_key)
                            .into_iter()
                            .find_map(|ancestor| {
                                let ancestor_fid = FocusId::new(ancestor);
                                if tree.is_focusable(ancestor_fid) {
                                    return Some(ancestor_fid);
                                }
                                let resolved = self
                                    .resolve_mounted_widget_key(ancestor)
                                    .unwrap_or(ancestor);
                                let resolved_fid = FocusId::new(resolved);
                                tree.is_focusable(resolved_fid).then_some(resolved_fid)
                            });
                        if let Some(ancestor_fid) = focusable_ancestor {
                            let ancestor_allowed = self.focus.active_modal_scope().is_none()
                                || self.focus.is_allowed_by_trap(tree, ancestor_fid);
                            if ancestor_allowed {
                                let prev_visual = self.focus.visual_active();
                                let changed = self.focus.request_focus_in_tree(
                                    tree,
                                    ancestor_fid,
                                    FocusCause::Pointer,
                                );
                                if changed.is_some() || self.focus.visual_active() != prev_visual {
                                    self.sync_focus_context();
                                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                                }
                                if let Some(fc) = changed {
                                    widget_dirty = widget_dirty.merge(self.emit_focus_changed(fc));
                                }
                            }
                        } else if self.focus.active_modal_scope().is_none()
                            && self.focus.focused().is_some()
                        {
                            let changed = self.focus.blur();
                            self.sync_focus_context();
                            if let Some(fc) = changed {
                                widget_dirty = widget_dirty.merge(self.emit_focus_changed(fc));
                            }
                            widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                        } else if self.focus.visual_active() {
                            let changed = self.focus.focused().and_then(|cur| {
                                self.focus
                                    .request_focus_in_tree(tree, cur, FocusCause::Pointer)
                            });
                            self.sync_focus_context();
                            if let Some(fc) = changed {
                                widget_dirty = widget_dirty.merge(self.emit_focus_changed(fc));
                            }
                            widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                        }
                    }
                }
                if !blocked_by_modal_trap {
                    if let Some(owner_key) = self.resolve_mounted_widget_key(*target_key) {
                        if let Some((rect, widget)) = self.mounted_widgets.get(&owner_key).cloned()
                        {
                            if widget.accepts_pointer_button_erased(*button) {
                                let w_evt = unbound_widgets::WidgetInputEvent::PointerDown {
                                    pos: *pos,
                                    button: *button,
                                    click_count: *click_count,
                                    shift: self.current_modifiers.shift,
                                };
                                let mut store = self.widget_state.borrow_mut();
                                let sub_key = (*target_key != owner_key).then_some(*target_key);
                                let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(owner_key)
                                    .with_sub_key(sub_key)
                                    .with_now_ms((self.time.max(0.0) * 1000.0).round() as u64)
                                    .with_modifiers(self.current_pointer_modifiers());
                                let reduce_outcome = widget.reduce_erased(
                                    owner_key,
                                    rect,
                                    &w_evt,
                                    &reduce_ctx,
                                    &mut store,
                                );
                                let changed = reduce_outcome.is_consumed();
                                let pending_copy = Self::take_widget_pending_clipboard_copy(
                                    widget.as_ref(),
                                    owner_key,
                                    &mut store,
                                );
                                drop(store);
                                if let Some(copy_text) = pending_copy {
                                    self.ctx.clipboard_set(&copy_text);
                                }
                                if reduce_outcome.absorbs_gesture() {
                                    self.pointer_gesture_absorption
                                        .begin_widget(owner_key, *button);
                                    widget_gesture_absorbed = true;
                                }
                                if changed {
                                    let is_split_pane = self.is_split_widget_key(owner_key);
                                    if reduce_outcome.absorbs_gesture() || is_split_pane {
                                        self.force_rebuild = true;
                                        widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                    } else if self.sync_form_binding(owner_key) {
                                        widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                    } else {
                                        widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                                    }
                                    widget_consumed = true;
                                }
                            }
                        }
                    }
                }
            }
            AppEvent::DragStart { node, pos, button } => {
                let resolved_node = self.resolve_mounted_widget_key(*node).unwrap_or(*node);
                let is_split_dragging =
                    *button == PointerButton::Left && self.is_split_widget_dragging(resolved_node);
                if is_split_dragging {
                    if let Some((rect, widget)) = self.mounted_widgets.get(&resolved_node).cloned()
                    {
                        let w_evt = unbound_widgets::WidgetInputEvent::PointerDrag { pos: *pos };
                        let mut store = self.widget_state.borrow_mut();
                        let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(resolved_node)
                            .with_now_ms((self.time.max(0.0) * 1000.0).round() as u64)
                            .with_modifiers(self.current_pointer_modifiers());
                        let changed = widget
                            .reduce_erased(resolved_node, rect, &w_evt, &reduce_ctx, &mut store)
                            .is_consumed();
                        drop(store);
                        if changed {
                            self.force_rebuild = true;
                            widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            widget_consumed = true;
                        }
                    }
                } else if let Some(owner_key) = self.resolve_mounted_widget_key(*node)
                    && let Some((rect, widget)) = self.mounted_widgets.get(&owner_key).cloned()
                    && widget.accepts_pointer_button_erased(*button)
                {
                    let w_evt = unbound_widgets::WidgetInputEvent::PointerDrag { pos: *pos };
                    let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(owner_key)
                        .with_sub_key((*node != owner_key).then_some(*node))
                        .with_modifiers(self.current_pointer_modifiers());
                    let mut store = self.widget_state.borrow_mut();
                    let changed = widget
                        .reduce_erased(owner_key, rect, &w_evt, &reduce_ctx, &mut store)
                        .is_consumed();
                    drop(store);
                    if changed {
                        if self.sync_form_binding(owner_key) {
                            widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                        } else {
                            widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                        }
                        widget_consumed = true;
                    }
                }
            }
            AppEvent::Drag { node, pos, .. } => {
                if let Some(owner_key) = self.resolve_mounted_widget_key(*node) {
                    if let Some((rect, widget)) = self.mounted_widgets.get(&owner_key).cloned()
                        && self
                            .active_pointer_down_button
                            .is_none_or(|btn| widget.accepts_pointer_button_erased(btn))
                    {
                        let w_evt = unbound_widgets::WidgetInputEvent::PointerDrag { pos: *pos };
                        let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(owner_key)
                            .with_sub_key((*node != owner_key).then_some(*node))
                            .with_modifiers(self.current_pointer_modifiers());
                        let mut store = self.widget_state.borrow_mut();
                        let changed = widget
                            .reduce_erased(owner_key, rect, &w_evt, &reduce_ctx, &mut store)
                            .is_consumed();
                        drop(store);
                        if changed {
                            let is_split_pane = {
                                let store = self.widget_state.borrow();
                                store
                                    .get::<unbound_widgets::SplitPaneState>(owner_key)
                                    .is_some()
                                    || store
                                        .get::<unbound_widgets::SplitterBarState>(owner_key)
                                        .is_some()
                            };
                            if is_split_pane {
                                self.force_rebuild = true;
                                widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            } else if self.sync_form_binding(owner_key) {
                                widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            } else {
                                widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                            }
                            widget_consumed = true;
                        }
                    }
                }
            }
            AppEvent::PointerCancel { target } => {
                if self.icon_motions.on_release_all(self.ctx.motion_policy) {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
                let cancel_targets: Vec<u64> = if let Some(target_key) = target {
                    self.resolve_mounted_widget_key(*target_key)
                        .into_iter()
                        .collect()
                } else {
                    self.mounted_widgets
                        .iter()
                        .filter_map(|(&k, (_, w))| w.claims_pointer_drag_erased().then_some(k))
                        .collect()
                };
                let w_evt = unbound_widgets::WidgetInputEvent::PointerCancel;
                for owner_key in cancel_targets {
                    if let Some((rect, widget)) = self.mounted_widgets.get(&owner_key).cloned() {
                        let sub_key = target.filter(|&tk| tk != owner_key);
                        let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(owner_key)
                            .with_sub_key(sub_key)
                            .with_now_ms((self.time.max(0.0) * 1000.0).round() as u64)
                            .with_modifiers(self.current_pointer_modifiers());
                        let mut store = self.widget_state.borrow_mut();
                        let changed = widget
                            .reduce_erased(owner_key, rect, &w_evt, &reduce_ctx, &mut store)
                            .is_consumed();
                        drop(store);
                        if changed {
                            self.force_rebuild = true;
                            widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                        }
                    }
                }
            }
            AppEvent::PointerUp {
                target: None,
                button,
                ..
            } if !matches!(*button, PointerButton::Back | PointerButton::Forward) => {
                if self.icon_motions.on_release_all(self.ctx.motion_policy) {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
            }
            AppEvent::PointerUp {
                pos,
                target: Some(target_key),
                button,
            } if !matches!(*button, PointerButton::Back | PointerButton::Forward) => {
                let target_released = self
                    .icon_motions
                    .on_node_release(*target_key, self.ctx.motion_policy);
                let others_released = self.icon_motions.on_release_all(self.ctx.motion_policy);
                if target_released || others_released {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
                if let Some(owner_key) = self.resolve_mounted_widget_key(*target_key) {
                    if let Some((rect, widget)) = self.mounted_widgets.get(&owner_key).cloned()
                        && widget.accepts_pointer_button_erased(*button)
                    {
                        let w_evt = unbound_widgets::WidgetInputEvent::PointerUp {
                            pos: *pos,
                            button: *button,
                        };
                        let sub_key = (*target_key != owner_key).then_some(*target_key);
                        let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(owner_key)
                            .with_sub_key(sub_key)
                            .with_now_ms((self.time.max(0.0) * 1000.0).round() as u64)
                            .with_modifiers(self.current_pointer_modifiers());
                        let mut store = self.widget_state.borrow_mut();
                        let reduce_outcome =
                            widget.reduce_erased(owner_key, rect, &w_evt, &reduce_ctx, &mut store);
                        let changed = reduce_outcome.is_consumed();
                        drop(store);
                        if changed {
                            let is_split_pane = {
                                let store = self.widget_state.borrow();
                                store
                                    .get::<unbound_widgets::SplitPaneState>(owner_key)
                                    .is_some()
                                    || store
                                        .get::<unbound_widgets::SplitterBarState>(owner_key)
                                        .is_some()
                            };
                            if is_split_pane {
                                self.force_rebuild = true;
                                widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            } else if self.sync_form_binding(owner_key) {
                                widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            } else {
                                widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                            }
                            widget_consumed = true;
                        }
                    }
                }
            }
            AppEvent::Wheel {
                delta,
                target: Some(target_key),
                ..
            } => {
                if let Some(route) = self.resolve_mounted_widget_route(*target_key)
                    && let Some((rect, widget)) = self.mounted_widgets.get(&route.host_key).cloned()
                {
                    let w_evt = unbound_widgets::WidgetInputEvent::Wheel { delta: *delta };
                    let reduce_ctx =
                        route.to_reduce_ctx_with_modifiers(false, self.current_pointer_modifiers());
                    let mut store = self.widget_state.borrow_mut();
                    let reduce_outcome =
                        widget.reduce_erased(route.host_key, rect, &w_evt, &reduce_ctx, &mut store);
                    drop(store);
                    let consumed = reduce_outcome.is_consumed();
                    if let Some(intent) = reduce_outcome.intent {
                        pending_widget_intent =
                            Some((route.host_key, route.active_sub_key, intent));
                    }
                    if consumed {
                        if pending_widget_intent.is_none() && self.sync_form_binding(route.host_key)
                        {
                            widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                        } else {
                            widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                        }
                        widget_consumed = true;
                    }
                }
            }
            AppEvent::Text { text } => {
                if let Some(focused_key) = self.ctx.focused_raw()
                    && let Some(route) = self.resolve_mounted_widget_route(focused_key)
                    && let Some((rect, widget)) = self.mounted_widgets.get(&route.host_key).cloned()
                {
                    let w_evt = unbound_widgets::WidgetInputEvent::TextInput(text.clone());
                    let reduce_ctx =
                        route.to_reduce_ctx_with_modifiers(false, self.current_pointer_modifiers());
                    let mut store = self.widget_state.borrow_mut();
                    let reduce_outcome =
                        widget.reduce_erased(route.host_key, rect, &w_evt, &reduce_ctx, &mut store);
                    drop(store);
                    let consumed = reduce_outcome.is_consumed();
                    if let Some(intent) = reduce_outcome.intent {
                        pending_widget_intent =
                            Some((route.host_key, route.active_sub_key, intent));
                    }
                    if consumed {
                        if self.path_picker_inputs.contains_key(&route.host_key) {
                            self.on_path_picker_text_changed(route.host_key);
                            widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                        }
                        if pending_widget_intent.is_none() && self.sync_form_binding(route.host_key)
                        {
                            widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                        } else {
                            widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                        }
                        widget_consumed = true;
                    }
                }
            }
            AppEvent::Key {
                key,
                pressed,
                modifiers,
            } => {
                if *pressed && *key == AppKey::Escape && self.cancel_active_panel_stack_drag() {
                    self.force_rebuild = true;
                    widget_dirty = widget_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    widget_consumed = true;
                }
                if *pressed
                    && *key == AppKey::Escape
                    && (self.external_drag_hover_active
                        || self.managed_external_drag_hud.is_some()
                        || self.pending_path_picker_drop.is_some())
                {
                    widget_dirty = widget_dirty.merge(self.cancel_external_drag_session());
                    widget_consumed = true;
                }
                if *pressed && *key == AppKey::Escape && self.builtin_text_context_menu.is_some() {
                    self.builtin_text_context_menu = None;
                    self.force_rebuild = true;
                    widget_dirty = widget_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    widget_consumed = true;
                }
                if *pressed && *key == AppKey::Escape && !self.active_select_popups.is_empty() {
                    let top_modal = self.overlays.top_modal_node();
                    let candidate_idx = self
                        .active_select_popups
                        .iter()
                        .enumerate()
                        .filter(|(_, popup)| {
                            top_modal.is_none_or(|modal_key| {
                                let popup_key = select_popup_key(popup.select_key);
                                self.is_key_in_overlay_subtree(popup.select_key, modal_key)
                                    || self.is_key_in_overlay_subtree(popup_key, modal_key)
                            })
                        })
                        .max_by_key(|(idx, popup)| {
                            let popup_key = select_popup_key(popup.select_key);
                            let z = self
                                .resolve_node_overlay_info(popup_key)
                                .or_else(|| self.resolve_node_overlay_info(popup.select_key))
                                .map_or(0, |(_, _, z)| z);
                            (z, *idx)
                        })
                        .map(|(idx, _)| idx);
                    if let Some(idx) = candidate_idx {
                        let popup = self.active_select_popups.remove(idx);
                        let mut store = self.widget_state.borrow_mut();
                        let st = store.entry::<unbound_widgets::SelectState>(popup.select_key);
                        st.close();
                        drop(store);
                        let popup_key = select_popup_key(popup.select_key);
                        self.dismissed_select_popups.insert(popup_key);
                        self.overlays.unregister_layer_overlay(popup_key);
                        self.sync_overlay_context();
                        widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                        widget_consumed = true;
                    }
                }
                if let Some(focused_target) =
                    self.ctx.event_target.or_else(|| self.ctx.focused_raw())
                    && self.ctx.is_focused(focused_target)
                    && let Some(route) = self.resolve_mounted_widget_route(focused_target)
                    && let Some((rect, widget)) = self.mounted_widgets.get(&route.host_key).cloned()
                {
                    let target_key = route.host_key;
                    if !*pressed {
                        let chord = key.chord(*modifiers);
                        let w_evt = unbound_widgets::WidgetInputEvent::KeyUp(chord);
                        let reduce_ctx = route.to_reduce_ctx_with_modifiers(
                            false,
                            Self::pointer_modifiers_from(*modifiers),
                        );
                        let mut store = self.widget_state.borrow_mut();
                        let reduce_outcome =
                            widget.reduce_erased(target_key, rect, &w_evt, &reduce_ctx, &mut store);
                        drop(store);
                        let consumed = reduce_outcome.is_consumed();
                        if let Some(intent) = reduce_outcome.intent {
                            pending_widget_intent =
                                Some((target_key, route.active_sub_key, intent));
                        }
                        if consumed {
                            if pending_widget_intent.is_none() && self.sync_form_binding(target_key)
                            {
                                widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            } else {
                                widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                            }
                            widget_consumed = true;
                        }
                    } else {
                        let mut clipboard_handled = false;
                        if keyboard_dispatch::is_path_picker_browse_activation_key(*key, *modifiers)
                            && (self.trigger_managed_path_picker_browse(focused_target)
                                || (target_key != focused_target
                                    && self.trigger_managed_path_picker_browse(target_key)))
                        {
                            widget_consumed = true;
                            clipboard_handled = true;
                        } else if self.try_handle_path_picker_completion_key(
                            focused_target,
                            *key,
                            *modifiers,
                        ) {
                            widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            widget_consumed = true;
                            clipboard_handled = true;
                        }
                        if !clipboard_handled
                            && self.ctx.event_target.is_none()
                            && !self.shortcut_engine.bindings().is_empty()
                            && !self.ctx.ime_preedit_active
                            && !crate::input_arbiter::InputArbiter::is_l0_widget_command_blocked(
                                self.ctx.is_text_input_active(),
                                self.ctx.ime_preedit_active,
                                *key,
                                *modifiers,
                            )
                        {
                            let active_stack = self.collect_active_shortcut_context_stack();
                            let ctx_refs = active_stack.context_names();
                            let input_chord = InputChord::from(key.chord(*modifiers));
                            let shortcut_event = ShortcutInputEvent::Press {
                                chord: input_chord,
                                position: self.ctx.pointer,
                                now: self.time,
                            };
                            let matches = self.shortcut_engine.process(shortcut_event, &ctx_refs);
                            for m in matches {
                                let w_evt = unbound_widgets::WidgetInputEvent::Command {
                                    id: m.action,
                                    phase: m.phase,
                                };
                                let reduce_ctx = route.to_reduce_ctx_with_modifiers(
                                    self.ctx.is_key_repeat(),
                                    Self::pointer_modifiers_from(*modifiers),
                                );
                                let mut store = self.widget_state.borrow_mut();
                                let reduce_outcome = widget.reduce_erased(
                                    target_key,
                                    rect,
                                    &w_evt,
                                    &reduce_ctx,
                                    &mut store,
                                );
                                let pending_copy = Self::take_widget_pending_clipboard_copy(
                                    widget.as_ref(),
                                    target_key,
                                    &mut store,
                                );
                                drop(store);
                                if let Some(copy_text) = pending_copy {
                                    self.ctx.clipboard_set(&copy_text);
                                }
                                let consumed = reduce_outcome.is_consumed();
                                if let Some(intent) = reduce_outcome.intent {
                                    pending_widget_intent =
                                        Some((target_key, route.active_sub_key, intent));
                                }
                                if consumed {
                                    widget_dirty = widget_dirty
                                        .merge(self.drain_panel_stack_header_action(target_key));
                                    if pending_widget_intent.is_none()
                                        && self.sync_form_binding(target_key)
                                    {
                                        widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                    } else {
                                        widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                                    }
                                    widget_consumed = true;
                                    clipboard_handled = true;
                                    break;
                                }
                            }
                        }
                        if !clipboard_handled {
                            let chord = key.chord(*modifiers);
                            let w_evt = unbound_widgets::WidgetInputEvent::KeyDown(chord);
                            let reduce_ctx = route.to_reduce_ctx_with_modifiers(
                                self.ctx.is_key_repeat(),
                                Self::pointer_modifiers_from(*modifiers),
                            );
                            let mut store = self.widget_state.borrow_mut();
                            let was_address_bar_editing = *key == AppKey::Escape
                                && widget.as_any().is::<unbound_widgets::AddressBarDesc>()
                                && store
                                    .get::<unbound_widgets::AddressBarState>(target_key)
                                    .is_some_and(|st| st.editing);
                            let reduce_outcome = widget.reduce_erased(
                                target_key,
                                rect,
                                &w_evt,
                                &reduce_ctx,
                                &mut store,
                            );
                            let address_bar_exited_editing = was_address_bar_editing
                                && store
                                    .get::<unbound_widgets::AddressBarState>(target_key)
                                    .is_some_and(|st| !st.editing);
                            let changed = reduce_outcome.is_consumed();
                            if let Some(intent) = reduce_outcome.intent {
                                pending_widget_intent =
                                    Some((target_key, route.active_sub_key, intent));
                            }
                            let pending_copy = Self::take_widget_pending_clipboard_copy(
                                widget.as_ref(),
                                target_key,
                                &mut store,
                            );
                            let pending_submit =
                                widget.as_any().is::<unbound_widgets::TextInputDesc>()
                                    && store
                                        .get_mut::<unbound_widgets::TextEditState>(target_key)
                                        .is_some_and(
                                            unbound_widgets::TextEditState::take_pending_submit,
                                        );
                            drop(store);
                            if let Some(copy_text) = pending_copy {
                                self.ctx.clipboard_set(&copy_text);
                            }
                            if pending_submit {
                                if self.commit_text_input(target_key, true) {
                                    widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                } else {
                                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                                }
                                widget_consumed = true;
                            } else if changed {
                                if matches!(*key, AppKey::Backspace | AppKey::Delete)
                                    && self.path_picker_inputs.contains_key(&target_key)
                                {
                                    self.on_path_picker_text_changed(target_key);
                                    widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                }
                                widget_dirty = widget_dirty
                                    .merge(self.drain_panel_stack_header_action(target_key));
                                if address_bar_exited_editing {
                                    self.force_rebuild = true;
                                    self.ctx.request_blur = true;
                                    widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                } else if pending_widget_intent.is_none()
                                    && self.sync_form_binding(target_key)
                                {
                                    widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                } else {
                                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                                }
                                widget_consumed = true;
                            }
                        }
                    }
                }
            }
            AppEvent::Ime { update } => {
                if let Some(focused_key) = self.ctx.focused_raw()
                    && let Some(route) = self.resolve_mounted_widget_route(focused_key)
                    && let Some((rect, widget)) = self.mounted_widgets.get(&route.host_key).cloned()
                {
                    let w_evt = if update.cancelled {
                        Some(unbound_widgets::WidgetInputEvent::ImeCancel)
                    } else if let Some(commit) = &update.commit {
                        Some(unbound_widgets::WidgetInputEvent::ImeCommit(commit.clone()))
                    } else if update.enabled || !update.preedit.is_empty() {
                        Some(unbound_widgets::WidgetInputEvent::ImePreedit {
                            text: update.preedit.clone(),
                            cursor: update.cursor_range.map(|(start, _)| start),
                        })
                    } else {
                        None
                    };
                    if let Some(w_evt) = w_evt {
                        let reduce_ctx = route
                            .to_reduce_ctx_with_modifiers(false, self.current_pointer_modifiers());
                        let mut store = self.widget_state.borrow_mut();
                        let reduce_outcome = widget.reduce_erased(
                            route.host_key,
                            rect,
                            &w_evt,
                            &reduce_ctx,
                            &mut store,
                        );
                        drop(store);
                        let consumed = reduce_outcome.is_consumed();
                        if let Some(intent) = reduce_outcome.intent {
                            pending_widget_intent =
                                Some((route.host_key, route.active_sub_key, intent));
                        }
                        if consumed {
                            if pending_widget_intent.is_none()
                                && self.sync_form_binding(route.host_key)
                            {
                                widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            } else {
                                widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                                if let Some(commit) = &update.commit {
                                    ime_commit_notify = Some(commit.clone());
                                }
                            }
                            widget_consumed = true;
                            ime_absorbed = true;
                        }
                    }
                }
            }
            AppEvent::ContextMenuAction { menu, path } => {
                if self.try_handle_panel_stack_context_menu_action(*menu, path) {
                    widget_dirty = widget_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    widget_consumed = true;
                    nav_context_menu_absorbed = true;
                }
            }
            AppEvent::OverlayDismissed { node } => {
                if self.try_dismiss_panel_stack_context_menu(*node) {
                    widget_dirty = widget_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
            }
            AppEvent::ContextMenu { node, pos } => {
                if self.try_open_panel_stack_context_menu(*node, *pos) {
                    widget_dirty = widget_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    widget_consumed = true;
                    nav_context_menu_absorbed = true;
                } else if let Some(owner_key) = self.resolve_mounted_widget_key(*node)
                    && let Some((rect, widget)) = self.mounted_widgets.get(&owner_key).cloned()
                    && let Some(nav_desc) = widget
                        .as_any()
                        .downcast_ref::<unbound_widgets::NavigationViewDesc>()
                {
                    let mut laid = nav_desc.clone();
                    laid.rect = rect;
                    let mut store = self.widget_state.borrow_mut();
                    let opened = if let Some(nav_state) =
                        store.get_mut::<unbound_widgets::NavigationViewState>(owner_key)
                    {
                        nav_state.sync_viewport(&laid, rect.width());
                        let layout = laid.compute_layout(nav_state);
                        nav_state.handle_context_menu(&laid, &layout, *pos)
                    } else {
                        false
                    };
                    drop(store);
                    if opened {
                        widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                        widget_consumed = true;
                        nav_context_menu_absorbed = true;
                    }
                }
            }
            _ => {}
        }

        self.ctx.widget_consumed = widget_consumed;
        let escape_absorbed = widget_consumed
            && matches!(
                event,
                AppEvent::Key {
                    key: AppKey::Escape,
                    pressed: true,
                    ..
                }
            );
        let text_absorbed = widget_consumed && matches!(event, AppEvent::Text { .. });
        let mut outcome = if ime_absorbed {
            if let Some(text) = ime_commit_notify {
                self.app
                    .reduce(&mut self.state, AppEvent::Text { text }, &mut self.ctx)
            } else {
                EventOutcome::new(widget_dirty)
            }
        } else if widget_gesture_absorbed
            || escape_absorbed
            || text_absorbed
            || nav_context_menu_absorbed
            || select_disabled_absorbed
        {
            EventOutcome::stopping(widget_dirty)
        } else {
            self.app.reduce(&mut self.state, event, &mut self.ctx)
        };
        self.ctx.widget_consumed = false;
        outcome.dirty = outcome.dirty.merge(widget_dirty);
        if outcome.dirty.contains(DirtyFlags::LAYOUT)
            && !self.active_preview_capture_targets.is_empty()
        {
            self.preview_targets_stale_this_frame = true;
        }
        if widget_consumed
            || select_committed_stop_propagation
            || core::mem::take(&mut self.ctx.pointer_propagation_stopped)
        {
            outcome.propagation = Propagation::Stop;
        }
        if let Some((intent_host, intent_sub, intent)) = pending_widget_intent {
            let intent_dirty = self.dispatch_widget_intent(intent_host, intent_sub, intent);
            outcome.dirty = outcome.dirty.merge(intent_dirty);
        }
        if let Some(backdrop) = self.ctx.pending_backdrop.take() {
            self.backdrop_intent = AppearanceIntent::Material(backdrop);
        }
        if let Some(strength) = self.ctx.pending_backdrop_strength.take() {
            self.backdrop_strength = strength;
        }
        if let Some((key, cause)) = self.ctx.request_focus.take() {
            self.last_programmatic_focus_key = (cause == FocusCause::Programmatic).then_some(key);
            let fid = FocusId::new(key);
            let tree = self.collector.focus_tree();
            if tree.is_focusable(fid) && self.focus.is_allowed_by_trap(tree, fid) {
                let changed = self.focus.request_focus_in_tree(tree, fid, cause);
                self.pending_focus_request = None;
                self.sync_focus_context();
                if let Some(fc) = changed {
                    let host_dirty = self.emit_focus_changed(fc);
                    outcome.dirty = outcome.dirty.merge(host_dirty);
                }
            } else {
                self.focus.request_focus(fid, cause);
                self.pending_focus_request = Some((key, cause));
            }
        }
        if core::mem::take(&mut self.ctx.request_blur) {
            let changed = self.focus.blur();
            self.pending_focus_request = None;
            self.sync_focus_context();
            if let Some(fc) = changed {
                let host_dirty = self.emit_focus_changed(fc);
                outcome.dirty = outcome.dirty.merge(host_dirty);
            }
        }
        if let Some(backwards) = self.ctx.pending_landmark_cycle.take() {
            match self.focus.handle_f6(self.collector.focus_tree(), backwards) {
                F6Result::Moved(fc) => {
                    self.record_perf_monitor_return_focus(fc.from, fc.to);
                    if let Some(next_fid) = fc.to {
                        self.request_bring_into_view(next_fid.raw());
                    }
                    self.sync_focus_context();
                    let host_dirty = self.emit_focus_changed(fc);
                    outcome.dirty = outcome
                        .dirty
                        .merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT | host_dirty);
                }
                F6Result::Consumed | F6Result::PassThrough => {}
            }
        }
        self.sync_edge_autoscroll_request();
        if let Some(target) = self.ctx.request_bring_into_view.take() {
            self.request_bring_into_view(target);
        }
        self.sync_marquee_drag_request();
        if core::mem::take(&mut self.ctx.request_cancel_drag) {
            self.ctx.request_capture = None;
            self.clear_edge_autoscroll();
            let _ = self.cancel_marquee_select();
            let _ = self.cancel_item_reorder();
            let _ = self.cancel_data_drag();
            let cancelled = self.router.cancel();
            self.sync_router_context();
            if let Some(ev) = cancelled {
                let extra = self.reduce_pointer(ev);
                outcome.dirty = outcome.dirty.merge(extra);
            }
        }
        if let Some(capture_req) = self.ctx.request_capture.take() {
            let evicted = match capture_req {
                CaptureRequest::Grab(node) => self.router.grab_capture(node),
                CaptureRequest::Release => self.router.release_capture(),
            };
            self.sync_router_context();
            if let Some(ev) = evicted {
                let extra = self.reduce_pointer(ev);
                outcome.dirty = outcome.dirty.merge(extra);
            }
        }
        self.sync_focus_context();
        self.collect_timer_requests();
        self.collect_custom_viewport_requests();
        self.mark(outcome.dirty);
        outcome
    }

    pub(crate) fn mark(&mut self, flags: DirtyFlags) {
        self.dirty = self.dirty.merge(flags);
        if flags != DirtyFlags::NONE {
            self.only_builtin_anim_dirty = false;
        }
        if flags.needs_rebuild() {
            self.force_rebuild = true;
        }
    }

    fn pressed_ancestors_for(&self, pressed: Option<u64>) -> ([u64; 8], u8) {
        let mut out = [0u64; 8];
        let Some(pressed_key) = pressed else {
            return (out, 0);
        };
        if unbound_devtools::is_devtools_key(pressed_key) {
            return (out, 0);
        }
        let mut len = 0usize;
        for ancestor in self.ancestors_of(pressed_key).into_iter().skip(1) {
            if len >= out.len() {
                break;
            }
            if unbound_devtools::is_devtools_key(ancestor) {
                continue;
            }
            let opted_in = self
                .node_keys
                .get(&ancestor)
                .copied()
                .or_else(|| self.world.find_key(ancestor))
                .and_then(|id| self.world.get(id))
                .is_some_and(|data| data.desc.has(NodeFlags::RECEIVE_ANCESTOR_HOVER));
            if opted_in {
                out[len] = ancestor;
                len += 1;
            }
        }
        (out, len as u8)
    }

    pub(crate) fn sync_router_context(&mut self) {
        self.sync_pointer_cooldown_from_context();
        self.sync_drag_guard_config_from_context();
        if let Some(session) = self.auto_scroll {
            self.ctx.hovered = None;
            self.ctx.hovered_ancestors.clear();
            self.ctx.pressed = None;
            self.ctx.pressed_ancestors.clear();
            self.ctx.cursor =
                auto_scroll_cursor::auto_scroll_cursor_kind(session.axes, session.direction);
            return;
        }
        if self.inspector.enabled() {
            let dock = self.inspector.devtools().dock;
            if dock.is_docked() {
                if self.inspector.devtools().resizing {
                    self.ctx.hovered = None;
                    self.ctx.hovered_ancestors.clear();
                    self.ctx.pressed = None;
                    self.ctx.pressed_ancestors.clear();
                    self.ctx.cursor = match dock {
                        unbound_devtools::DevToolsDockSide::Right
                        | unbound_devtools::DevToolsDockSide::Left => {
                            unbound_widgets::splitter_cursor(
                                unbound_widgets::ScrollAxis::Horizontal,
                            )
                        }
                        unbound_devtools::DevToolsDockSide::Bottom => {
                            unbound_widgets::splitter_cursor(unbound_widgets::ScrollAxis::Vertical)
                        }
                        unbound_devtools::DevToolsDockSide::Undocked => CursorKind::Default,
                    };
                    return;
                }
                if self.inspector.splitter_drag_origin().is_some() {
                    self.ctx.hovered = None;
                    self.ctx.hovered_ancestors.clear();
                    self.ctx.pressed = None;
                    self.ctx.pressed_ancestors.clear();
                    let active_panel = self.inspector.devtools().active_panel;
                    let horizontal_split = if active_panel == unbound_devtools::DevToolsPanel::Vram
                    {
                        let layout = self.devtools_layout();
                        layout.splitter_rect.size.x <= layout.splitter_rect.size.y
                    } else {
                        dock.is_horizontal_split()
                    };
                    self.ctx.cursor = unbound_widgets::splitter_cursor(if horizontal_split {
                        unbound_widgets::ScrollAxis::Horizontal
                    } else {
                        unbound_widgets::ScrollAxis::Vertical
                    });
                    return;
                }
                if self
                    .inspector
                    .devtools()
                    .text_selection
                    .is_some_and(|sel| sel.dragging)
                {
                    self.ctx.hovered = None;
                    self.ctx.hovered_ancestors.clear();
                    self.ctx.cursor = CursorKind::Text;
                    return;
                }
                let pos = self.ctx.pointer + self.devtools_content_viewport().origin;
                let layout = self.devtools_layout();
                let hit_devtools = self.devtools_hit_at(pos);
                let in_panel = hit_devtools.is_some() || layout.panel_rect.contains_point(pos);
                if in_panel {
                    self.ctx.hovered = None;
                    self.ctx.hovered_ancestors.clear();
                    self.ctx.pressed = self.router.pointer().pressed();
                    self.ctx.cursor =
                        hit_devtools.map_or(CursorKind::Default, |(_, cursor)| cursor);
                    return;
                }
            }
            if self.inspector.devtools().pick_mode.is_active() {
                self.ctx.hovered = None;
                self.ctx.hovered_ancestors.clear();
                self.ctx.pressed = None;
                self.ctx.pressed_ancestors.clear();
                self.ctx.cursor = CursorKind::Crosshair;
                return;
            }
        }
        self.ctx.hovered = self
            .router
            .hover()
            .filter(|&k| !unbound_devtools::is_devtools_key(k));
        self.ctx.hovered_ancestors.clear();
        self.ctx.hovered_ancestors.extend(
            self.router
                .hovered_ancestors()
                .iter()
                .copied()
                .filter(|&k| !unbound_devtools::is_devtools_key(k)),
        );
        self.ctx.pressed = self.effective_pressed_node();
        let (pressed_ancestors, pressed_ancestors_len) =
            self.pressed_ancestors_for(self.ctx.pressed);
        self.ctx.pressed_ancestors.clear();
        self.ctx
            .pressed_ancestors
            .extend_from_slice(&pressed_ancestors[..usize::from(pressed_ancestors_len)]);
        if let Some(resize_cursor) = self.popup_resize_session.active_cursor() {
            self.app_cursor_override = Some(resize_cursor);
            self.ctx.cursor = resize_cursor;
        } else {
            self.ctx.cursor = self
                .app_cursor_override
                .unwrap_or_else(|| self.router.cursor());
        }
    }

    pub fn request_bring_into_view(&mut self, target: u64) {
        self.pending_bring_into_view = Some(keyboard_dispatch::BringIntoViewRequest::new(target));
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    fn process_pending_bring_into_view(&mut self) -> bool {
        let Some(req) = self.pending_bring_into_view.take() else {
            return false;
        };
        let Some(target_rect) = self
            .widget_rect(req.target)
            .or_else(|| self.collector.semantics.get(req.target).map(|n| n.bounds))
        else {
            return false;
        };
        let ancestor_targets = self.ancestor_scroll_targets_inner_to_outer(req.target);
        if ancestor_targets.is_empty() {
            return false;
        }
        let layers: Vec<(keyboard_dispatch::NestedScrollLayer, Option<f64>)> = {
            let store = self.widget_state.borrow();
            ancestor_targets
                .iter()
                .map(|target| match target {
                    crate::runtime::scroll::ScrollTarget::Physical(area) => {
                        let current_offset = store
                            .get::<unbound_widgets::ScrollState>(area.id)
                            .map_or(Vec2::ZERO, unbound_widgets::ScrollState::offset);
                        let max_x = if area.axis.horizontal() {
                            (area.content_size.x - area.viewport.size.x).max(0.0)
                        } else {
                            0.0
                        };
                        let max_y = if area.axis.vertical() {
                            (area.content_size.y - area.viewport.size.y).max(0.0)
                        } else {
                            0.0
                        };
                        (
                            keyboard_dispatch::NestedScrollLayer {
                                viewport: area.viewport,
                                sticky_insets: area.sticky_insets,
                                current_offset,
                                max_offset: Vec2::new(max_x, max_y),
                            },
                            None,
                        )
                    }
                    crate::runtime::scroll::ScrollTarget::Logical(area) => {
                        let max_scroll_px = target.logical_max_scroll_px().unwrap_or(0.0);
                        if max_scroll_px <= 0.5 {
                            return (
                                keyboard_dispatch::NestedScrollLayer {
                                    viewport: area.viewport,
                                    sticky_insets: unbound_abi::Edges::ZERO,
                                    current_offset: Vec2::ZERO,
                                    max_offset: Vec2::ZERO,
                                },
                                None,
                            );
                        }
                        let before = (area.scroll_ratio.clamp(0.0, 1.0) * max_scroll_px)
                            .min(1_000_000.0) as f32;
                        let after = ((1.0 - area.scroll_ratio.clamp(0.0, 1.0)) * max_scroll_px)
                            .min(1_000_000.0) as f32;
                        let (cur, max) = match area.axis {
                            unbound_widgets::ScrollbarAxis::Horizontal => {
                                (Vec2::new(before, 0.0), Vec2::new(before + after, 0.0))
                            }
                            unbound_widgets::ScrollbarAxis::Vertical => {
                                (Vec2::new(0.0, before), Vec2::new(0.0, before + after))
                            }
                        };
                        (
                            keyboard_dispatch::NestedScrollLayer {
                                viewport: area.viewport,
                                sticky_insets: unbound_abi::Edges::ZERO,
                                current_offset: cur,
                                max_offset: max,
                            },
                            Some(max_scroll_px),
                        )
                    }
                })
                .collect()
        };
        let layer_geoms: Vec<keyboard_dispatch::NestedScrollLayer> =
            layers.iter().map(|(l, _)| *l).collect();
        let deltas = keyboard_dispatch::compute_nested_bring_into_view_deltas(
            target_rect,
            req.margin,
            &layer_geoms,
        );
        let mut moved_any = false;
        for ((target, (layer, logical_max_px)), delta) in
            ancestor_targets.iter().zip(layers.iter()).zip(deltas)
        {
            if delta.length() <= 0.01 {
                continue;
            }
            match target {
                crate::runtime::scroll::ScrollTarget::Physical(area) => {
                    let area_id = area.id;
                    let next_offset = layer.current_offset + delta;
                    self.scroll_persistence.cancel_on_user_interrupt(area_id);
                    let desc = area.to_scroll_view_desc();
                    let after_offset = {
                        let mut store = self.widget_state.borrow_mut();
                        let state = store.use_state_or_init::<unbound_widgets::ScrollState>(
                            area_id,
                            unbound_widgets::ScrollState::new,
                        );
                        let before = state.offset();
                        state.jump_to(&desc, next_offset);
                        let after = state.offset();
                        ((after - before).length() > 0.01).then_some(after)
                    };
                    if let Some(after) = after_offset {
                        moved_any = true;
                        self.force_rebuild = true;
                        let _ = self.dispatch(AppEvent::ScrollChanged {
                            target: area_id,
                            offset: after,
                        });
                    }
                }
                crate::runtime::scroll::ScrollTarget::Logical(area) => {
                    let Some(max_px) = *logical_max_px else {
                        continue;
                    };
                    let axis_delta = match area.axis {
                        unbound_widgets::ScrollbarAxis::Horizontal => f64::from(delta.x),
                        unbound_widgets::ScrollbarAxis::Vertical => f64::from(delta.y),
                    };
                    let next_ratio = (area.scroll_ratio + axis_delta / max_px).clamp(0.0, 1.0);
                    if (next_ratio - area.scroll_ratio).abs() <= 1e-12 {
                        continue;
                    }
                    self.scroll_persistence.cancel_on_user_interrupt(area.id);
                    self.scroll_persistence
                        .record_live_logical_ratio(area.id, next_ratio);
                    if let Some(st) = self
                        .widget_state
                        .borrow_mut()
                        .get_mut::<unbound_widgets::LogicalScrollbar>(area.id)
                    {
                        st.set_scroll_ratio(next_ratio);
                    }
                    moved_any = true;
                    self.force_rebuild = true;
                    let _ = self.dispatch(AppEvent::LogicalScrollRatioChanged {
                        target: area.id,
                        axis: area.axis,
                        ratio: next_ratio,
                        source: crate::LogicalScrollSource::BringIntoView,
                    });
                }
            }
        }
        if moved_any {
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        moved_any
    }

    pub(crate) fn sync_a11y_projection(&mut self) {
        let current_ad = self
            .focus
            .active_descendant()
            .map(|(host, desc)| (host.raw(), desc.raw()));
        if self.last_projected_active_descendant != current_ad {
            if let Some((prev_host, _)) = self.last_projected_active_descendant
                && current_ad.map(|(host, _)| host) != Some(prev_host)
            {
                self.collector
                    .semantics
                    .set_active_descendant(prev_host, None);
            }
            self.last_projected_active_descendant = current_ad;
            if let Some((host, desc)) = current_ad {
                self.collector
                    .semantics
                    .set_active_descendant(host, Some(desc));
                self.pending_bring_into_view =
                    Some(keyboard_dispatch::BringIntoViewRequest::new(desc));
            }
        } else if let Some((host, desc)) = current_ad {
            self.collector
                .semantics
                .set_active_descendant(host, Some(desc));
        }

        let top_modal = self.overlays.top_modal_node();
        if let Some(modal_key) = top_modal {
            if self.collector.semantics.get(modal_key).is_none() {
                let bounds = self
                    .overlays
                    .stack()
                    .entries()
                    .iter()
                    .rev()
                    .find(|entry| entry.node == modal_key)
                    .map_or(
                        Rect::new(0.0, 0.0, self.ctx.viewport.x, self.ctx.viewport.y),
                        |entry| entry.bounds,
                    );
                let mut modal_node = unbound_a11y::A11yNode::new(Role::Dialog, "Modal", bounds);
                modal_node.modal = true;
                self.collector.semantics.upsert(modal_key, modal_node);
            } else {
                self.collector.semantics.retain_frame_key(modal_key);
            }
            let sem_root = self.collector.semantics.root();
            let root_children: Vec<u64> = self.collector.semantics.children_of(sem_root).to_vec();
            for child_id in root_children {
                if child_id != modal_key && self.is_node_descendant_of_overlay(child_id, modal_key)
                {
                    self.collector.semantics.reparent(child_id, modal_key);
                }
            }
        }
        self.collector.semantics.set_active_modal_root(top_modal);
    }

    fn is_active_portal_boundary(&self, key: u64, id: NodeId) -> bool {
        if self
            .overlays
            .stack()
            .visible_entries()
            .any(|entry| entry.node == key)
        {
            return true;
        }
        if key != 0
            && (self.overlays.is_dismissed(key) || self.dismissed_select_popups.contains(&key))
        {
            return false;
        }
        self.world
            .get(id)
            .is_some_and(|data| data.desc.has(NodeFlags::PORTAL_ROOT))
    }

    fn sync_mounted_widgets_context(&mut self) {
        let mut keys = self.ctx.mounted_widget_keys.borrow_mut();
        keys.clear();
        keys.extend(self.mounted_widgets.keys().copied());
        for (&sub_key, &owner_key) in &self.hit_owners {
            if self.mounted_widgets.contains_key(&owner_key) {
                keys.insert(sub_key);
            }
        }
    }

    fn sync_layout_parents_context(&mut self) {
        let mut parents = self.ctx.layout_parent_keys.borrow_mut();
        parents.clear();
        let mut rects = self.ctx.layout_widget_rects.borrow_mut();
        rects.clear();
        for (&key, &node_id) in &self.node_keys {
            if key == 0 {
                continue;
            }
            let Some(node) = self.world.get(node_id) else {
                continue;
            };
            rects.insert(key, node.world_rect);
            if node.state.contains(unbound_world::NodeState::PORTAL) {
                continue;
            }
            let mut cur = node.parent;
            let mut prev = node_id;
            let mut steps = 0usize;
            while cur != prev && steps < 256 {
                let Some(anc) = self.world.get(cur) else {
                    break;
                };
                if anc.desc.key != 0 && anc.desc.key != key {
                    parents.insert(key, anc.desc.key);
                    break;
                }
                if anc.state.contains(unbound_world::NodeState::PORTAL) {
                    break;
                }
                prev = cur;
                cur = anc.parent;
                steps += 1;
            }
        }
        for (&sub_key, &owner_key) in &self.hit_owners {
            if sub_key != 0 && owner_key != 0 && sub_key != owner_key {
                parents.entry(sub_key).or_insert(owner_key);
            }
        }
    }
}

pub(crate) fn sync_icon_atlas_page_sizes_from(
    icon_atlas: &mut unbound_icons::IconAtlas,
    atlases: &unbound_gpu::atlas::AtlasSet,
) {
    for layer in 0..atlases.r8.layers() {
        if let Some(size) = atlases.r8.page_size(layer) {
            icon_atlas.sync_page_size(unbound_icons::IconAtlasFormat::R8, layer, size);
        }
    }
    for layer in 0..atlases.rgba.layers() {
        if let Some(size) = atlases.rgba.page_size(layer) {
            icon_atlas.sync_page_size(unbound_icons::IconAtlasFormat::Rgba8, layer, size);
        }
    }
}
