use crate::ActiveContentAnimations;
use crate::AnimationDemandTracker;
use crate::AppContext;
use crate::AppEvent;
use crate::AppRuntime;
use crate::Application;
use crate::CpuRedrawTier;
use crate::DirtyFlags;
use crate::EventOutcome;
use crate::MAX_BUBBLE_DEPTH;
use crate::ManagedTooltipState;
use crate::Modifiers;
use crate::PointerGestureAbsorption;
use crate::ROOT;
use crate::SharedAppWaker;
use crate::TabHitTarget;
use crate::TabSubHit;
use crate::TitleBarBinding;
use crate::WindowClosePolicy;
use crate::WindowCommand;
use crate::appearance::AppearanceIntent;
use crate::assets::AssetHub;
use crate::caret_blink::CaretBlinkController;
use crate::clipboard_screenshot::ContextMenuScreenshotPolicy;
use crate::external_drag_probe;
use crate::form::FormBindingStore;
use crate::inspector::Inspector;
use crate::local_hover::LocalHoverState;
use crate::memo::ViewMemoCache;
use crate::multi_window::WindowGeometry;
use crate::normalize_monitor_id;
use crate::overlay_manager::OverlayManager;
use crate::performance::PerformanceCollector;
use crate::persistence::ScrollPersistenceManager;
use crate::render_capture_store::RenderCaptureStore;
use crate::resizable_popup::PopupResizeCommit;
use crate::resizable_popup::PopupResizeSession;
use crate::resizable_popup::ResizableSpec;
use crate::resizable_popup::ResizeBehaviorMode;
use crate::resizable_popup::ResizeHandle;
use crate::resizable_popup::ResolvedResizeBounds;
use crate::runtime::{build_passthrough_shortcut_engine, runtime_command_registry_for_host};
use crate::scheduler::TimerQueue;
use crate::snapshot_cache_pool::ActivePreviewCaptureScheduler;
use crate::snapshot_cache_pool::DEFAULT_SNAPSHOT_POOL_MAX_BYTES;
use crate::state_store::WidgetStateStore;
use crate::text_copy_fallback;
use crate::tray::ManagedTrayHost;
use crate::window_content_overlay::WindowContentOverlayState;
use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;
use std::cell::RefCell;
use std::cell::RefMut;
use std::rc::Rc;
use std::sync::Arc;
use unbound_abi::Edges;
use unbound_input::CursorKind;
use unbound_input::FocusManager;
use unbound_input::KeymapOverrides;
use unbound_input::PointerConfig;
use unbound_input::Router;
use unbound_input::ShortcutContextStack;
use unbound_layout::LayoutEngine;
use unbound_layout::LayoutStats;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_platform::WindowRegion;
use unbound_text::GlyphCache;
use unbound_text::TextEngine;
use unbound_widgets::CpuStageTiming;
use unbound_widgets::SceneCollector;
use unbound_widgets::diff::SceneDiff;
use unbound_workspace::DragSessionArbitrator;
use unbound_workspace::GlobalDragState;
use unbound_world::UiWorld;

impl<A: Application> AppRuntime<A> {
    pub fn with_tray_backend(
        app: A,
        viewport: Vec2,
        tray_backend: Arc<dyn unbound_platform::TrayBackend>,
    ) -> Self {
        Self::with_tray_backend_and_host_capabilities(
            app,
            viewport,
            tray_backend,
            crate::host_capabilities::HostCapabilities::desktop_app(),
        )
    }

    pub fn with_tray_backend_and_host_capabilities(
        mut app: A,
        viewport: Vec2,
        tray_backend: Arc<dyn unbound_platform::TrayBackend>,
        host_capabilities: crate::host_capabilities::HostCapabilities,
    ) -> Self {
        let mut ctx = AppContext::new(viewport);
        if !host_capabilities.scale_osd {
            ctx.set_scale_osd_config(crate::scale_osd::ScaleOsdConfig::disabled());
        }
        if !host_capabilities.cross_window_docking {
            ctx.set_dock_drop_enabled(false);
        }
        let initial_devtools_policy = if !host_capabilities.devtools {
            unbound_devtools::DevToolsPolicy::Disabled
        } else if host_capabilities.is_bare_surface() {
            unbound_devtools::DevToolsPolicy::HotkeyOnly
        } else {
            unbound_devtools::DevToolsPolicy::Enabled
        };
        ctx.devtools_policy = initial_devtools_policy;
        let widget_state = Rc::new(RefCell::new(WidgetStateStore::new()));
        let tray_host = Rc::new(RefCell::new(ManagedTrayHost::with_backend(tray_backend)));
        let timers = TimerQueue::new();
        let (async_tx, async_rx) = crossbeam_channel::unbounded();
        let waker = SharedAppWaker::new();
        ctx.share_state(Rc::clone(&widget_state));
        ctx.share_tray_host(Rc::clone(&tray_host));
        ctx.share_timer_tokens(timers.tokens());
        ctx.install_async(async_tx.clone(), waker.clone());
        let state = Box::new(app.init(&mut ctx));
        let initial_backdrop = ctx.pending_backdrop.take().unwrap_or(None);
        let initial_backdrop_strength = ctx
            .pending_backdrop_strength
            .take()
            .unwrap_or(ctx.backdrop_strength);
        let mut collector = SceneCollector::new(ROOT);
        collector.set_surface_context(ctx.surface_context());
        collector.set_outline_metrics(ctx.outline_metrics());
        collector.set_focus_visual_policy(ctx.focus_visual_policy());
        let initial_command_registry = runtime_command_registry_for_host(&host_capabilities);
        let initial_keymap_overrides = KeymapOverrides::new();
        let initial_shortcut_engine =
            initial_command_registry.build_engine(&initial_keymap_overrides);
        let initial_passthrough_shortcut_engine =
            build_passthrough_shortcut_engine(&initial_command_registry, &initial_keymap_overrides);
        let mut runtime = Self {
            app,
            state,
            ctx,
            router: Router::default(),
            focus: FocusManager::default(),
            pending_focus_request: None,
            pressed_key_session: None,
            last_active_modal_scope: None,
            pending_bring_into_view: None,
            last_projected_active_descendant: None,
            enter_key_held: false,
            enter_key_suppressed_until_release: false,
            context_menu_runtime_states: FxHashMap::default(),
            collector,
            prev_frame_snapshot_source: unbound_widgets::SceneSnapshotSource::default(),
            previous_primitives: Vec::new(),
            previous_payloads: Vec::new(),
            previous_inspector_params: Vec::new(),
            compare_diff_params: Vec::new(),
            previous_compare_diff_params: Vec::new(),
            previous_transforms: Vec::new(),
            previous_clips: Vec::new(),
            diff: SceneDiff::Whole,
            dirty: DirtyFlags::ALL,
            backdrops: Vec::new(),
            time: 0.0,
            pending_wall_clock_advance: 0.0,
            frame_count: 0,
            scene_revision: 0,
            deferred_atlas_uploads: Vec::new(),
            deferred_external_texture_ops: Vec::new(),
            deferred_managed_external_texture_ops: Vec::new(),
            deferred_bc7_ops: Vec::new(),
            deferred_tile_atlas_ops: Vec::new(),
            deferred_scene_upload_whole: false,
            deferred_aux_changed: false,
            pending_viewport_pass_ops: Vec::new(),
            force_rebuild: true,
            world: UiWorld::new(),
            layout: LayoutEngine::new(),
            text_engine: TextEngine::new(),
            glyph_cache: GlyphCache::new(),
            icon_atlas: unbound_icons::IconAtlas::new(),
            asset_hub: AssetHub::new(),
            snapshot_cache_pool: None,
            active_preview_scheduler: ActivePreviewCaptureScheduler::default(),
            active_preview_capture_targets: Vec::new(),
            preview_targets_stale_this_frame: false,
            active_preview_custom_viewport_epoch: 0,
            snapshot_theme_generation: 1,
            snapshot_last_viewport_bucket: None,
            snapshot_last_dpi_bucket: None,
            snapshot_pool_last_observed_purge_epoch: 0,
            snapshot_pool_last_observed_effective_budget: DEFAULT_SNAPSHOT_POOL_MAX_BYTES,
            snapshot_pool_suppress_auto_capture_this_frame: false,
            pending_post_frame_roi_capture: None,
            completed_post_frame_roi_capture: None,
            pending: Vec::new(),
            mounted_widgets: FxHashMap::default(),
            active_tick_widgets: Vec::new(),
            retained_anim_slots: Vec::new(),
            only_builtin_anim_dirty: false,
            last_frame_ran_layout: false,
            last_overlay_audit: crate::testing::OverlayStackAudit::default(),
            last_damage_rect: None,
            last_cpu_redraw_tier: CpuRedrawTier::Skipped,
            tier1_zero_layout_frames: 0,
            tier2_direct_patch_frames: 0,
            tier2_fallback_count: 0,
            hit_router_skipped_frames: 0,
            last_tick_keep_animating: false,
            last_tick_app_animating: false,
            focusable_containers: FxHashSet::default(),
            sub_widget_rects: FxHashMap::default(),
            layout_revision: 0,
            last_hovered_widget: None,
            local_hover: LocalHoverState::new(),
            widget_state,
            timers,
            async_rx,
            scope_shortcut_contexts: FxHashMap::default(),
            pointer_target_contexts: FxHashMap::default(),
            locked_pointer_target: None,
            shortcut_consumed_pointer_button: None,
            active_pointer_down_button: None,
            key_context: None,
            shortcut_engine: initial_shortcut_engine,
            passthrough_shortcut_engine: initial_passthrough_shortcut_engine,
            input_passthrough_nodes: FxHashSet::default(),
            input_passthrough_rects: Vec::new(),
            command_registry: initial_command_registry,
            keymap_overrides: initial_keymap_overrides,
            shortcut_context_stack: ShortcutContextStack::new(),
            on_keymap_override_changed: None,
            last_focused: None,
            inspector: Inspector::new(),
            console_subscription: None,
            last_observed_console_revision: 0,
            devtools_policy: initial_devtools_policy,
            context_menu_screenshot_policy: ContextMenuScreenshotPolicy::default(),
            last_frame_text_arena: text_copy_fallback::FrameTextArena::new(),
            last_right_click_pos: None,
            devtools_top_inset_override: None,
            full_viewport: viewport,
            last_devtools_content_viewport: Rect::new(0.0, 0.0, viewport.x, viewport.y),
            devtools_undocked_router: Router::new(PointerConfig::default()),
            devtools_undocked_focus: FocusManager::default(),
            devtools_undocked_focus_tree: unbound_input::FocusTree::new(),
            devtools_undocked_semantics: unbound_a11y::Semantics::new(ROOT),
            devtools_undocked_ime_preedit_active: false,
            devtools_undocked_ime_preedit: String::new(),
            devtools_undocked_focused_rect: None,
            devtools_docked_focused_rect: None,
            devtools_overlay_session: None,
            perf_monitor_return_focus: None,
            devtools_undocked_pointer: Vec2::ZERO,
            devtools_undocked_modifiers: Modifiers::default(),
            devtools_undocked_viewport: None,
            pending_devtools_window_drag: false,
            devtools_pending_target_switch: None,
            pending_docked_vram_preview: None,
            pending_docked_preview_slots: [None, None],
            last_bound_frame_preview_slots: [None, None],
            frame_pixel_history_cache: None,
            pending_frame_pixel_history: None,
            pending_frame_export: false,
            pending_clipboard_screenshot: None,
            last_clipboard_screenshot_feedback: None,
            frame_last_canvas_click_ms: None,
            pending_vram_export: None,
            active_vram_readback: None,
            active_vram_encode_rx: None,
            vram_export_dir: None,
            vram_pan_last_pos: None,
            vram_pan_button: None,
            vram_last_canvas_click_ms: None,
            vram_last_row_click: None,
            performance: {
                let mut collector = PerformanceCollector::new();
                collector.managed_overlay = host_capabilities.perf_overlay;
                collector.click_through = host_capabilities.is_bare_surface();
                collector
            },
            render_captures: RenderCaptureStore::new(),
            mcp_live_diagnostic_mode: None,
            host_primitive_count: 0,
            host_backdrop_count: 0,
            host_glyph_count: 0,
            last_host_offset: Vec2::ZERO,
            last_frame_cpu_timing: CpuStageTiming::default(),
            allocator_stats_provider: None,
            debug_sanitizers: false,
            clear_alpha: 1.0,
            backdrop_intent: AppearanceIntent::Material(initial_backdrop),
            backdrop_strength: initial_backdrop_strength,
            premultiplied_surface: false,
            node_keys: FxHashMap::default(),
            hit_owners: FxHashMap::default(),
            overlay_hit_owners: FxHashMap::default(),
            seen_keys: FxHashSet::default(),
            vanished_nodes_scratch: Vec::new(),
            declared_children: FxHashMap::default(),
            ephemeral_nodes: Vec::new(),
            memo_cache: ViewMemoCache::new(),
            last_layout_stats: LayoutStats::default(),
            layout_initialized: false,
            overlays: OverlayManager::new(),
            window_content_overlay: WindowContentOverlayState::new(),
            scroll_areas: Vec::new(),
            logical_viewports: Vec::new(),
            managed_scroll_area_persistence: FxHashMap::default(),
            active_settings_expanders: Rc::new(RefCell::new(Vec::new())),
            active_panel_stacks: Rc::new(RefCell::new(Vec::new())),
            animation_demand: Rc::new(RefCell::new(AnimationDemandTracker::default())),
            active_content_animations: Rc::new(RefCell::new(ActiveContentAnimations::default())),
            layout_transitions: crate::layout_transition::LayoutTransitionRuntime::new(),
            overlay_motion: crate::overlay_motion::OverlayMotionRuntime::new(),
            icon_motions: crate::icon_motion::IconMotionController::new(),
            shimmer_phase: 0.0,
            spinner_phase: 0.0,
            scroll_persistence: ScrollPersistenceManager::new(),
            popup_resize_session: PopupResizeSession::new(),
            pending_resizable_modals: Vec::new(),
            registered_resizable_modals: Vec::new(),
            active_modal_resize_drag: false,
            popup_resize_drag_moved: false,
            pointer_gesture_absorption: PointerGestureAbsorption::default(),
            auto_scroll: None,
            auto_scroll_disabled: FxHashSet::default(),
            edge_autoscroll: None,
            drag_arbitrator: DragSessionArbitrator::new(),
            drag_guard: unbound_workspace::DragGuardSession::new(),
            global_drag_state: GlobalDragState::new(),
            suppress_pointer_up_button: None,
            outbound_drag_active: false,
            external_drag_hover_active: false,
            external_drag_probe: external_drag_probe::ExternalDragProbeCoordinator::new(
                crate::splash::WakeHandle::new(),
            ),
            last_seen_external_drag_probe_gen: 0,
            managed_external_drag_hud_enabled: host_capabilities.external_drag_hud,
            managed_external_drag_hud: None,
            active_managed_external_drag_hud_carrier: None,
            drag_proxy_content: None,
            scrollbar_press_consumed: false,
            last_pointer_down_stopped: false,
            last_pointer_down_stopped_node: None,
            last_click_consumed_target: None,
            last_left_click_record: None,
            last_pointer_down_target: None,
            active_split_drag: None,
            suppress_context_menu_on_up: false,
            last_pointer_down_path: Vec::new(),
            last_pointer_down_position: None,
            last_pointer_down_isolated_owner: None,
            title_bar_bindings: FxHashMap::default(),
            title_bar_binding_seq: 0,
            title_bar_slot_shields: FxHashSet::default(),
            window_commands: Vec::new(),
            app_exit_invoked: false,
            last_effective_scale: 1.0,
            applied_cjk_family: None,
            applied_ui_font_family: None,
            applied_mono_font_family: None,
            applied_font_scale: 1.0,
            applied_surface_context: unbound_widgets::SurfaceContext::default()
                .with_supports_backdrop(true),
            semantic_intents: FxHashMap::default(),
            semantic_regions: Vec::new(),
            form_bindings: FormBindingStore::new(),
            bound_action_keys: FxHashSet::default(),
            unhit_bound_action_keys: Vec::new(),
            registered_selects: Vec::new(),
            active_select_popups: Vec::new(),
            pending_select_commits: FxHashMap::default(),
            select_controlled_rollback_count: 0,
            last_left_click_target: None,
            active_address_bars: Vec::new(),
            registered_address_bar_overlays: FxHashSet::default(),
            frame_address_bar_overlays: FxHashSet::default(),
            active_search_boxes: Vec::new(),
            address_bar_hover_popovers: FxHashMap::default(),
            search_box_hover_popovers: FxHashMap::default(),
            context_menu_hover_popovers: FxHashMap::default(),
            context_menu_hover_sessions: FxHashMap::default(),
            dismissed_select_popups: FxHashSet::default(),
            active_context_menus: Vec::new(),
            builtin_text_context_menu: None,
            active_context_menu_tooltip_overlay: None,
            context_menu_submenu_paths: FxHashMap::default(),
            active_context_menu_slider_drag: None,
            context_menu_lazy_dispatched: FxHashMap::default(),
            window_screen_origin: (0, 0),
            last_moved_pos: None,
            window_owner_id: unbound_platform::WindowId(0),
            active_native_popups: FxHashMap::default(),
            exploded_view: crate::exploded_view::ExplodedViewState::new(),
            exploded_raw_prim_tags: Vec::new(),
            exploded_raw_canvas_tags: Vec::new(),
            exploded_raw_region_tags: Vec::new(),
            exploded_last_tree_click: None,
            detached_native_popup_overlays: FxHashSet::default(),
            tooltip_pending_indices: FxHashSet::default(),
            avoidance_session: crate::avoidance_session::AvoidanceSession::default(),
            pending_frame_exclusion_zones: Vec::new(),
            pending_avoidance_dt_sec: 0.0,
            has_active_avoidance_animations: false,
            resize_settle_deadline_ms: None,
            native_popup_dismiss_suppress: None,
            pending_flyout_placements: Vec::new(),
            pending_declarative_overlay_nodes: Vec::new(),
            active_resizable_flyouts: Vec::new(),
            active_flyout_resize_drag: None,
            pending_flyout_auto_focus_scopes: Vec::new(),
            flyout_subtree_relayout_count: 0,
            last_frame_split_z_tiers: 0,
            pending_backdrop_split_z: FxHashMap::default(),
            managed_tooltip: ManagedTooltipState::default(),
            app_cursor_override: None,
            custom_viewport_slots: FxHashMap::default(),
            custom_viewport_last_physical: FxHashMap::default(),
            custom_viewport_last_entries: Vec::new(),
            last_texture_blurs: Vec::new(),
            last_blur_primitive_targets: Vec::new(),
            custom_viewport_pending_dispatches: 0,
            custom_viewport_render_scale_overrides: FxHashMap::default(),
            custom_viewport_scale_dirty: false,
            custom_viewport_frame_resize_count: 0,
            current_modifiers: Modifiers::default(),
            tray_host,
            waker,
            caret_blink: CaretBlinkController::new(),
            scale_osd_captured_left: false,
            registered_path_pickers: Vec::new(),
            registered_path_pickers_meta: Vec::new(),
            path_picker_drop_targets: Vec::new(),
            path_picker_drop_targets_handle:
                crate::path_picker_drop::PathPickerDropTargetsHandle::new(),
            pending_path_picker_drop: None,
            last_path_picker_drop_outcome: None,
            last_inbound_drag_consumed_by_widget: false,
            path_picker_inputs: FxHashMap::default(),
            managed_path_pickers: FxHashMap::default(),
            in_flight_path_pickers: FxHashMap::default(),
            path_completer: None,
            path_completion_cache: FxHashMap::default(),
            path_picker_descs: FxHashMap::default(),
            path_picker_persisted_history: std::collections::BTreeMap::new(),
            text_input_last_committed: FxHashMap::default(),
            last_programmatic_focus_key: None,
            host_capabilities,
        };
        runtime
            .ctx
            .set_dock_drop_enabled(host_capabilities.cross_window_docking);
        runtime.collect_timer_requests();
        runtime.collect_custom_viewport_requests();
        runtime
    }

    pub fn set_tray_backend(&mut self, backend: Arc<dyn unbound_platform::TrayBackend>) {
        self.tray_host.borrow_mut().set_backend(backend);
    }

    pub fn drain_tray_events(&mut self) -> DirtyFlags {
        self.drain_tray_events_with_list().0
    }

    pub fn drain_tray_events_with_list(
        &mut self,
    ) -> (DirtyFlags, Vec<unbound_platform::TrayEvent>) {
        let events = self.tray_host.borrow().drain_events();
        let mut dirty = DirtyFlags::NONE;
        for &ev in &events {
            dirty = dirty.merge(self.dispatch(AppEvent::Tray(ev)));
        }
        self.mark(dirty);
        (dirty, events)
    }

    pub fn report_tray_heartbeats(&self) {
        self.tray_host.borrow().report_heartbeats();
    }

    #[must_use]
    pub fn has_live_tray(&self) -> bool {
        self.tray_host.borrow().has_live_tray()
    }

    pub fn set_window_close_policy(&mut self, policy: WindowClosePolicy) {
        self.ctx.set_window_close_policy(policy);
    }

    #[must_use]
    pub const fn window_close_policy(&self) -> WindowClosePolicy {
        self.ctx.window_close_policy()
    }

    #[must_use]
    pub fn tray_host(&self) -> core::cell::Ref<'_, ManagedTrayHost> {
        self.tray_host.borrow()
    }

    #[must_use]
    pub(crate) fn tray_host_handle(&self) -> Rc<RefCell<ManagedTrayHost>> {
        Rc::clone(&self.tray_host)
    }

    #[must_use]
    pub fn tray_host_mut(&self) -> RefMut<'_, ManagedTrayHost> {
        self.tray_host.borrow_mut()
    }

    #[must_use]
    pub fn resolve_tab_close_target(&self, node: u64) -> Option<(u64, TabHitTarget)> {
        self.resolve_tab_middle_close_target(node)
    }

    #[must_use]
    pub const fn is_performance_monitor_active(&self) -> bool {
        self.performance.is_active()
    }

    pub(crate) fn handle_perf_monitor_control_action(
        &mut self,
        target_key: u64,
    ) -> Option<DirtyFlags> {
        if !self.performance.managed_overlay
            || !self.performance.is_overlay_visible()
            || self.performance.click_through
        {
            return None;
        }
        match self.performance.handle_action(target_key) {
            unbound_widgets::PerformanceMonitorAction::None => None,
            unbound_widgets::PerformanceMonitorAction::CopySnapshot => {
                let summary = self.performance.snapshot().format_summary();
                self.ctx.clipboard_set(&summary);
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
                Some(DirtyFlags::PAINT)
            }
            unbound_widgets::PerformanceMonitorAction::ModeChanged(_)
            | unbound_widgets::PerformanceMonitorAction::MetricChanged(_)
            | unbound_widgets::PerformanceMonitorAction::CornerChanged(_)
            | unbound_widgets::PerformanceMonitorAction::PausedChanged(_) => {
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
                Some(DirtyFlags::PAINT)
            }
        }
    }

    pub fn take_accessibility_update_for_window(
        &mut self,
        scale_factor: f32,
        window_title: &str,
        logical_size: (f32, f32),
    ) -> Option<accesskit::TreeUpdate> {
        let root = self.collector.semantics.root();
        self.collector.semantics.get(root)?;
        self.collector
            .semantics
            .take_accessibility_update(scale_factor, window_title, logical_size)
    }

    pub(crate) fn begin_viewport_resize(&mut self) {
        self.avoidance_session.set_resizing(true);
        self.resize_settle_deadline_ms = Some(self.now_ms().saturating_add(180));
    }

    pub fn resize(&mut self, size: Vec2) -> DirtyFlags {
        let size = Vec2::new(size.x.max(1.0), size.y.max(1.0));
        let prev_full = self.full_viewport;
        let scale = self.ctx.effective_scale();
        self.full_viewport = size;
        self.ctx.physical_viewport = Vec2::new(size.x * scale, size.y * scale);
        let content_vp = self.devtools_content_viewport();
        self.last_devtools_content_viewport = content_vp;
        self.ctx.viewport = content_vp.size;
        self.last_effective_scale = scale;
        if self.exploded_view.is_active() {
            self.sync_exploded_router_resolver();
        }
        if (size - prev_full).length() > 0.01 {
            self.begin_viewport_resize();
        }
        self.force_rebuild = true;
        let flags = self
            .dispatch(AppEvent::Resize {
                size: content_vp.size,
            })
            .merge(DirtyFlags::LAYOUT);
        self.mark(flags);
        flags
    }

    #[must_use]
    pub const fn popup_resize_session(&self) -> &PopupResizeSession {
        &self.popup_resize_session
    }

    #[expect(clippy::too_many_arguments)]
    pub fn begin_popup_resize(
        &mut self,
        popup_key: u64,
        spec: &ResizableSpec,
        handle: ResizeHandle,
        mode: ResizeBehaviorMode,
        start_pointer: Vec2,
        start_size: Vec2,
        bounds: ResolvedResizeBounds,
    ) -> CursorKind {
        let cursor = self.popup_resize_session.begin_drag(
            popup_key,
            spec,
            handle,
            mode,
            start_pointer,
            start_size,
            bounds,
        );
        self.app_cursor_override = Some(cursor);
        self.ctx.cursor = cursor;
        self.mark(DirtyFlags::PAINT);
        cursor
    }

    pub fn update_popup_resize_preview(&mut self, current_pointer: Vec2) -> Option<Vec2> {
        let preview = self.popup_resize_session.drag_to_preview(current_pointer)?;
        if let Some(cursor) = self.popup_resize_session.active_cursor() {
            self.app_cursor_override = Some(cursor);
            self.ctx.cursor = cursor;
        }
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        Some(preview)
    }

    pub fn commit_popup_resize(&mut self) -> Option<PopupResizeCommit> {
        let commit = {
            let mut store = self.widget_state.borrow_mut();
            self.popup_resize_session
                .commit_drag(store.popup_sizes_mut())
        }?;
        self.app_cursor_override = None;
        self.sync_router_context();
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        Some(commit)
    }

    pub fn cancel_popup_resize(&mut self) -> bool {
        if self.popup_resize_session.cancel_drag().is_none() {
            return false;
        }
        self.app_cursor_override = None;
        self.sync_router_context();
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        true
    }

    pub fn drain_window_commands(&mut self) -> Vec<WindowCommand> {
        let mut cmds = core::mem::take(&mut self.window_commands);
        cmds.append(&mut self.ctx.pending_window_commands);
        cmds
    }

    pub fn open_window(&mut self, config: unbound_platform::WindowConfig) {
        self.window_commands.push(WindowCommand::OpenWindow(config));
    }

    pub fn close_window(&mut self, id: unbound_platform::WindowId) {
        self.window_commands.push(WindowCommand::CloseWindow(id));
    }

    pub fn open_floating_window(
        &mut self,
        config: unbound_platform::WindowConfig,
        placement: Option<unbound_platform::FloatingPlacementStrategy>,
    ) {
        self.window_commands
            .push(WindowCommand::OpenFloatingWindow { config, placement });
    }

    pub fn open_floating_window_with_tag(
        &mut self,
        config: unbound_platform::WindowConfig,
        placement: Option<unbound_platform::FloatingPlacementStrategy>,
        tag: u64,
    ) {
        self.window_commands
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
        self.window_commands
            .push(WindowCommand::SetWindowVisibleNoActivate { id, visible });
    }

    pub fn set_window_outer_position(&mut self, x: i32, y: i32) {
        self.window_commands
            .push(WindowCommand::SetOuterPosition { x, y });
    }

    pub fn set_window_outer_rect_current(&mut self, rect: unbound_platform::ScreenRect) {
        self.window_commands.push(WindowCommand::SetOuterRect(rect));
    }

    pub fn set_window_min_size(&mut self, min_size: Option<(u32, u32)>) {
        self.window_commands
            .push(WindowCommand::SetMinSize(min_size));
    }

    pub fn set_window_max_size(&mut self, max_size: Option<(u32, u32)>) {
        self.window_commands
            .push(WindowCommand::SetMaxSize(max_size));
    }

    pub fn set_window_maximized(&mut self, maximized: bool) {
        self.window_commands.push(WindowCommand::SetMaximized {
            maximized,
            normal_bounds: None,
        });
    }

    pub fn set_window_maximized_with_bounds(
        &mut self,
        maximized: bool,
        normal_bounds: Option<unbound_platform::ScreenRect>,
    ) {
        self.window_commands.push(WindowCommand::SetMaximized {
            maximized,
            normal_bounds,
        });
    }

    pub fn set_window_region(&mut self, region: Option<WindowRegion>) {
        self.window_commands
            .push(WindowCommand::SetWindowRegion(region));
    }

    pub fn set_window_always_on_top(&mut self, id: unbound_platform::WindowId, topmost: bool) {
        self.window_commands
            .push(WindowCommand::SetWindowAlwaysOnTop { id, topmost });
    }

    pub fn set_window_outer_rect(
        &mut self,
        id: unbound_platform::WindowId,
        rect: unbound_platform::ScreenRect,
    ) {
        self.window_commands
            .push(WindowCommand::SetWindowOuterRect { id, rect });
    }

    pub fn snap_floating_window(
        &mut self,
        id: unbound_platform::WindowId,
        desired: unbound_platform::ScreenRect,
        snap_threshold: i32,
    ) {
        self.window_commands
            .push(WindowCommand::SnapFloatingWindow {
                id,
                desired,
                snap_threshold,
            });
    }

    pub fn close_floating_window(&mut self, id: unbound_platform::WindowId) {
        self.window_commands
            .push(WindowCommand::CloseFloatingWindow(id));
    }

    pub fn set_window_screen_origin(
        &mut self,
        origin: (i32, i32),
        owner_id: unbound_platform::WindowId,
    ) {
        self.window_screen_origin = origin;
        self.window_owner_id = owner_id;
        self.ctx.window_id = owner_id;
        self.ctx.window_outer_bounds.x = origin.0;
        self.ctx.window_outer_bounds.y = origin.1;
    }

    pub fn set_window_outer_bounds(&mut self, bounds: unbound_platform::ScreenRect) {
        self.ctx.window_outer_bounds = bounds;
    }

    pub fn set_window_normal_bounds(&mut self, bounds: Option<unbound_platform::ScreenRect>) {
        self.ctx.window_normal_bounds = bounds;
    }

    pub fn set_monitor_id(&mut self, monitor_id: Option<u64>) {
        self.ctx.monitor_id = monitor_id.filter(|&id| id != 0);
    }

    pub fn request_close_outcome(&mut self) -> EventOutcome {
        self.dispatch_outcome(AppEvent::CloseRequested)
    }

    pub fn request_close(&mut self) -> DirtyFlags {
        self.request_close_outcome().dirty
    }

    pub fn window_moved(&mut self, x: i32, y: i32) -> DirtyFlags {
        self.ctx.window_outer_bounds.x = x;
        self.ctx.window_outer_bounds.y = y;
        if self.last_moved_pos == Some((x, y)) {
            return DirtyFlags::NONE;
        }
        self.last_moved_pos = Some((x, y));
        self.dispatch(AppEvent::Moved { x, y })
    }

    pub fn set_all_window_geometries(&mut self, geometries: Arc<Vec<WindowGeometry>>) {
        self.ctx.all_window_geometries = geometries;
    }

    pub fn set_monitor_work_areas(&mut self, areas: Arc<Vec<unbound_platform::MonitorWorkArea>>) {
        self.ctx.monitor_work_areas = areas;
    }

    #[must_use]
    pub fn monitor_work_areas(&self) -> &[unbound_platform::MonitorWorkArea] {
        self.ctx.monitor_work_areas()
    }

    #[must_use]
    pub fn all_window_geometries(&self) -> &[WindowGeometry] {
        self.ctx.all_window_geometries()
    }

    #[must_use]
    pub fn window_at_screen_pos(
        &self,
        screen_x: i32,
        screen_y: i32,
    ) -> Option<unbound_platform::WindowId> {
        self.ctx.window_at_screen_pos(screen_x, screen_y)
    }

    pub fn close_drag_proxy_ghost(&mut self) {
        self.window_commands
            .push(WindowCommand::CloseDragProxyGhost);
    }

    pub fn set_target_window_outer_position(
        &mut self,
        target: unbound_platform::WindowId,
        x: i32,
        y: i32,
    ) {
        self.window_commands
            .push(WindowCommand::SetTargetOuterPosition { target, x, y });
    }

    pub fn set_target_window_visible(&mut self, target: unbound_platform::WindowId, visible: bool) {
        self.window_commands
            .push(WindowCommand::SetTargetVisible { target, visible });
    }

    pub fn set_target_window_visual_stealth(
        &mut self,
        target: unbound_platform::WindowId,
        stealth: bool,
    ) {
        self.window_commands
            .push(WindowCommand::SetTargetVisualStealth { target, stealth });
    }

    pub fn set_target_window_visual_opacity(
        &mut self,
        target: unbound_platform::WindowId,
        opacity: f32,
    ) {
        self.window_commands
            .push(WindowCommand::SetTargetVisualOpacity { target, opacity });
    }

    pub fn activate_target_window(&mut self, target: unbound_platform::WindowId) {
        self.window_commands
            .push(WindowCommand::ActivateTargetWindow { target });
    }

    pub fn set_window_occluded(&mut self, occluded: bool) -> DirtyFlags {
        if self.ctx.window_occluded == occluded {
            return DirtyFlags::NONE;
        }
        self.ctx.window_occluded = occluded;
        self.dispatch(AppEvent::WindowOccluded(occluded))
    }

    pub fn set_window_minimized(&mut self, minimized: bool) -> DirtyFlags {
        if self.ctx.window_minimized == minimized {
            return DirtyFlags::NONE;
        }
        self.ctx.window_minimized = minimized;
        let mut extra = DirtyFlags::NONE;
        if minimized
            && self
                .icon_motions
                .on_hard_suppress_all(self.ctx.motion_policy)
        {
            extra = extra.merge(DirtyFlags::PAINT);
        }
        let flags = self
            .dispatch(AppEvent::WindowMinimized(minimized))
            .merge(extra);
        if extra != DirtyFlags::NONE {
            self.mark(extra);
        }
        flags
    }

    pub fn set_window_visible(&mut self, visible: bool) -> DirtyFlags {
        if self.ctx.window_visible == visible {
            return DirtyFlags::NONE;
        }
        self.ctx.window_visible = visible;
        self.dispatch(AppEvent::WindowVisibilityChanged(visible))
    }

    pub fn notify_monitor_changed(&mut self, monitor_id: isize) -> DirtyFlags {
        self.ctx.monitor_id = normalize_monitor_id(monitor_id);
        let flags = self
            .dispatch(AppEvent::MonitorChanged { monitor_id })
            .merge(DirtyFlags::PAINT);
        self.mark(flags);
        flags
    }

    #[must_use]
    pub const fn window_active(&self) -> bool {
        self.ctx.window_active
    }

    pub fn set_window_active(&mut self, active: bool) -> DirtyFlags {
        if self.ctx.window_active != active {
            self.ctx.window_active = active;
            DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    #[must_use]
    pub const fn force_active_appearance(&self) -> bool {
        self.ctx.force_active_appearance
    }

    #[must_use]
    pub const fn effective_window_active(&self) -> bool {
        self.ctx.effective_window_active()
    }

    pub fn set_force_active_appearance(&mut self, force: bool) -> DirtyFlags {
        if self.ctx.force_active_appearance != force {
            self.ctx.force_active_appearance = force;
            self.mark(DirtyFlags::CHROME_PAINT);
            DirtyFlags::CHROME_PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    pub fn sync_window_always_on_top(&mut self, topmost: bool) {
        if self.ctx.window_always_on_top != topmost {
            self.ctx.window_always_on_top = topmost;
            self.force_rebuild = true;
            self.mark(DirtyFlags::PAINT);
        }
    }

    pub fn set_window_fullscreen(&mut self, id: unbound_platform::WindowId, fullscreen: bool) {
        self.ctx
            .pending_window_commands
            .push(WindowCommand::SetWindowFullscreen { id, fullscreen });
    }

    pub fn sync_window_fullscreen(&mut self, fullscreen: bool) {
        if self.ctx.window_fullscreen != fullscreen {
            self.ctx.window_fullscreen = fullscreen;
            self.force_rebuild = true;
            self.mark(DirtyFlags::PAINT);
        }
    }

    pub fn sync_window_maximized(&mut self, maximized: bool) {
        if self.ctx.window_maximized != maximized {
            self.ctx.window_maximized = maximized;
            self.force_rebuild = true;
            self.mark(DirtyFlags::PAINT);
        }
    }

    pub fn sync_supports_global_window_positioning(&mut self, supported: bool) {
        self.ctx.supports_global_window_positioning = supported;
    }

    #[must_use]
    pub const fn supports_global_window_positioning(&self) -> bool {
        self.ctx.supports_global_window_positioning
    }

    #[must_use]
    pub(crate) fn primary_title_bar_binding(&self) -> Option<TitleBarBinding> {
        self.title_bar_bindings
            .values()
            .max_by_key(|b| (b.z_order, b.seq))
            .copied()
    }

    #[must_use]
    pub fn primary_title_bar_buttons(&self) -> Option<(u64, u64, u64)> {
        self.primary_title_bar_binding()
            .map(|b| (b.minimize_id, b.maximize_id, b.close_id))
    }

    #[must_use]
    pub fn active_title_bar_height(&self) -> f32 {
        self.primary_title_bar_binding().map_or(0.0, |b| b.height)
    }

    #[must_use]
    pub fn perf_monitor_safe_insets(&self) -> Edges {
        let mut insets = self.ctx.title_bar_safe_insets();
        let devtools_top = self.inspector.devtools().top_inset;
        if devtools_top.is_finite() && devtools_top > insets.top {
            insets.top = devtools_top;
        }
        insets
    }

    #[inline(never)]
    pub(crate) fn finalize_title_bar_slot_shields(
        &mut self,
        candidates: &[(u64, unbound_math::Rect)],
    ) {
        if candidates.is_empty() {
            return;
        }
        let candidate_keys: FxHashSet<u64> = candidates.iter().map(|(k, _)| *k).collect();
        let mut active_shields: FxHashSet<u64> = FxHashSet::default();
        for region in &self.collector.regions {
            if !region.receive_events {
                continue;
            }
            let start_key = region.node;
            if candidate_keys.contains(&start_key) {
                continue;
            }
            let owner_key = self
                .collector
                .hit_owners
                .iter()
                .rev()
                .find_map(|&(sub, owner)| (sub == start_key).then_some(owner));
            let Some(mut curr_id) = self
                .node_keys
                .get(&start_key)
                .copied()
                .or_else(|| owner_key.and_then(|k| self.node_keys.get(&k).copied()))
                .or_else(|| self.world.find_key(start_key))
                .or_else(|| owner_key.and_then(|k| self.world.find_key(k)))
            else {
                continue;
            };
            for _ in 0..MAX_BUBBLE_DEPTH {
                let Some(data) = self.world.get(curr_id) else {
                    break;
                };
                if data.desc.key != 0 && candidate_keys.contains(&data.desc.key) {
                    active_shields.insert(data.desc.key);
                }
                let parent_id = data.parent;
                if parent_id == curr_id {
                    break;
                }
                curr_id = parent_id;
            }
        }
        for &(key, rect) in candidates {
            if active_shields.contains(&key) && rect.width() > 0.0 && rect.height() > 0.0 {
                self.collector.regions.push(unbound_input::HitRegion::new(
                    key,
                    unbound_input::HitLayer::Canvas,
                    1,
                    rect,
                ));
            } else {
                self.title_bar_slot_shields.remove(&key);
            }
        }
    }

    pub(crate) fn reconcile_active_popup_resize_after_layout(&mut self) {
        if self.active_flyout_resize_drag.is_none() && !self.active_modal_resize_drag {
            return;
        }
        let still_alive = match self.popup_resize_session.active() {
            Some(active) if self.active_flyout_resize_drag.is_some() => self
                .active_resizable_flyouts
                .iter()
                .any(|f| f.overlay_key == active.popup_key),
            Some(active) if self.active_modal_resize_drag => self
                .registered_resizable_modals
                .iter()
                .any(|m| m.overlay_key == active.popup_key),
            _ => false,
        };
        if !still_alive {
            self.active_flyout_resize_drag = None;
            self.active_modal_resize_drag = false;
            self.popup_resize_drag_moved = false;
            self.pointer_gesture_absorption.clear_popup_resize();
            let _ = self.cancel_popup_resize();
            let _ = self.router.cancel();
        }
    }

    pub(crate) fn resolve_tab_middle_close_target(&self, node: u64) -> Option<(u64, TabHitTarget)> {
        match self.resolve_tab_sub_hit(node)? {
            (
                tabs_key,
                TabSubHit::Item {
                    target,
                    closable: true,
                },
            )
            | (tabs_key, TabSubHit::Close(target)) => Some((tabs_key, target)),
            _ => None,
        }
    }
}
