use crate::ActiveSelectPopup;
use crate::AppContext;
use crate::AppEventSender;
use crate::ColumnHeaderBarSpec;
use crate::CommandPaletteSpec;
use crate::ControlledAddressBarWidget;
use crate::CustomLayoutEmitContext;
use crate::CustomLayoutEmitter;
use crate::DagTableRowInput;
use crate::DagTableScrollSync;
use crate::DagTableSpec;
use crate::DisabledSelectOptionWidget;
use crate::DynamicSplitSnapshotEntry;
use crate::InlineBadgeStripSpec;
use crate::KeyDiscriminator;
use crate::MAX_BUBBLE_DEPTH;
use crate::MemoImpureSnapshot;
use crate::NavSidebarIconWidget;
use crate::NavigationContentPageConfig;
use crate::PendingWidget;
use crate::ROOT;
use crate::ScrollScopeBeginSpec;
use crate::ScrollViewConfig;
use crate::TextOverflow;
use crate::TitleBarBinding;
use crate::TitleBarSlots;
use crate::TreeViewCollapsingRowSnapshot;
use crate::TreeViewRowSnapshot;
use crate::TreeViewScrollSync;
use crate::TreeViewSkeletonRowSnapshot;
use crate::TreeViewSpec;
use crate::ViewBuilder;
use crate::VirtualViewportConfig;
use crate::WidgetSpec;
use crate::assets::ExternalTextureHandle;
use crate::build_custom_viewport_spec;
use crate::canvas_camera::CanvasCamera2D;
use crate::collapsible_split_pane::CollapsiblePaneMode;
use crate::collapsible_split_pane::CollapsiblePaneOptions;
use crate::collapsible_split_pane::CollapsiblePaneRuntimeState;
use crate::collapsible_split_pane::CollapsibleSplitConfig;
use crate::collapsible_split_pane::collapsible_side_pane_inner_key;
use crate::collapsible_split_pane::collapsible_side_pane_slot_key;
use crate::collapsible_split_pane::collapsible_split_first_key;
use crate::collapsible_split_pane::collapsible_split_inner_key;
use crate::collapsible_split_pane::collapsible_split_second_key;
use crate::collapsible_split_pane::collapsible_split_spacer_key;
use crate::collapsible_split_pane::compute_collapsible_split_geometry;
use crate::compute_rich_text_line_measure_fingerprint;
use crate::compute_text_measure_fingerprint;
use crate::compute_zoom_measure_fingerprint;
use crate::container_depth_z_offset;
use crate::content_transition::ContentPageSpec;
use crate::content_transition::ContentTransitionHostDesc;
use crate::content_transition::LoadingScopeState;
use crate::content_transition::SkeletonBoxWidget;
use crate::content_transition::SkeletonPresetWidget;
use crate::content_transition::SpinnerWidget;
use crate::cursor_kind_from_node_icon;
use crate::dialogs::StandardModal;
use crate::dialogs::command_palette_input_key;
use crate::extract_view_panic_summary;
use crate::i18n::I18nBundle;
use crate::key_scope::KeyScope;
use crate::layer_transition::CrossFadeLayer;
use crate::layer_transition::LayerCrossFadeState;
use crate::layout_pending;
use crate::layout_transition::LayoutTransitionConfig;
use crate::layout_transition::ListConfig;
use crate::layout_transition::ListLayout;
use crate::live_sub_widget_rect;
use crate::memo;
use crate::memo::MemoContextStamp;
use crate::memo::MemoInteractionStamp;
use crate::mix_key;
use crate::panel_stack::PanelBodySlotHeight;
use crate::panel_stack::PanelLayoutInput;
use crate::panel_stack::PanelStackBuilder;
use crate::panel_stack::PanelStackConfig;
use crate::panel_stack::PanelStackResizeDrag;
use crate::panel_stack::PanelStackResizeOp;
use crate::panel_stack::PanelStackRuntimeState;
use crate::panel_stack::compute_panel_stack_ghost_bar_rect;
use crate::panel_stack::compute_panel_stack_insertion_line_rect;
use crate::panel_stack::panel_stack_body_inner_key;
use crate::panel_stack::panel_stack_body_slot_key;
use crate::panel_stack::panel_stack_context_menu_key;
use crate::panel_stack::panel_stack_ghost_overlay_key;
use crate::panel_stack::panel_stack_header_chevron_key;
use crate::panel_stack::panel_stack_header_main_key;
use crate::panel_stack::panel_stack_header_row_key;
use crate::panel_stack::panel_stack_header_trailing_key;
use crate::panel_stack::panel_stack_insertion_line_key;
use crate::panel_stack::panel_stack_item_key;
use crate::panel_stack::panel_stack_live_region_key;
use crate::panel_stack::panel_stack_scroll_key;
use crate::panel_stack::panel_stack_splitter_key;
use crate::persistence::PersistedPanelStackState;
use crate::presence::DynamicSplitPaneEntry;
use crate::presence::DynamicSplitPanesConfig;
use crate::presence::DynamicSplitPanesRuntimeState;
use crate::presence::PresenceRuntimeState;
use crate::raw_transform_to_affine;
use crate::resolve_widget_output_icons;
use crate::scale_erased_ui_widget_for_font_scale;
use crate::settings::SettingsCard;
use crate::settings::select_option_key;
use crate::settings::select_popup_key;
use crate::state_store::WidgetStateStore;
use crate::text_copy_fallback::TextHitSpan;
use crate::ui_state_scope::UiStateScope;
use crate::video::VideoSurfaceDesc;
use crate::win11_breadcrumb_segment_key;
use crate::z_band_for_base;
use accesskit::Live;
use accesskit::Role;
use std::cell::RefCell;
use std::cell::RefMut;
use std::rc::Rc;
use std::sync::Arc;
use unbound_a11y::A11yAction;
use unbound_a11y::A11yActions;
use unbound_a11y::SemanticIntent;
use unbound_a11y::SemanticRegion;
use unbound_abi::Dim;
use unbound_abi::DimUnit;
use unbound_abi::LayerTier;
use unbound_abi::NodeFlags;
use unbound_abi::PORTAL_Z_BASE;
use unbound_abi::RawNodeDesc;
use unbound_anim::LayoutTransitionAxis;
use unbound_gpu::atlas::AtlasUpload;
use unbound_gpu::{ExternalTextureFilter, TextureAddressMode};
use unbound_input::CursorKind;
use unbound_input::PointerTargetContext;
use unbound_input::{FocusCause, FocusId, FocusScope, ScopeId};
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_text::TextStyle;
use unbound_theme::ThemeKind;
use unbound_widgets::BackdropRequest;
use unbound_widgets::CanvasTileDraw;
use unbound_widgets::CanvasTileLayerDesc;
use unbound_widgets::ControlState;
use unbound_widgets::Draw2dCommand;
use unbound_widgets::Draw2dListDesc;
use unbound_widgets::SceneCollector;
use unbound_widgets::WidgetOutput;
use unbound_widgets::badge::BadgeDesc;
use unbound_widgets::button::ButtonDesc;
use unbound_widgets::media_transport_controls::{MediaProgressBarDesc, MediaTransportControlsDesc};
use unbound_widgets::slider::SliderDesc;
use unbound_widgets::switch::SwitchDesc;
use unbound_workspace::GlobalDragState;
use unbound_world::NodeDebugMeta;
use unbound_world::NodeId;
use unbound_world::UiWorld;

impl<'a> ViewBuilder<'a> {
    #[must_use]
    pub const fn app_context(&self) -> &AppContext {
        self.app_ctx
    }

    #[must_use]
    pub const fn global_drag_state(&self) -> &GlobalDragState {
        self.global_drag_state
    }

    pub fn set_devtools_top_inset(&mut self, inset: f32) {
        if inset.is_finite() {
            self.devtools_top_inset_hint = Some(inset.max(0.0));
        }
    }

    #[must_use]
    pub fn icon_atlas_mut(&mut self) -> &mut unbound_icons::IconAtlas {
        self.icon_atlas
    }

    #[must_use]
    pub fn text_and_icon_atlas_mut(
        &mut self,
    ) -> (
        &mut unbound_text::TextEngine,
        &mut unbound_text::GlyphCache,
        &mut unbound_icons::IconAtlas,
        u64,
    ) {
        (
            self.text_engine,
            self.glyph_cache,
            self.icon_atlas,
            self.atlas_clock,
        )
    }

    #[must_use]
    pub fn context_and_shared_atlases_mut(
        &mut self,
    ) -> (
        &AppContext,
        &mut unbound_text::TextEngine,
        &mut unbound_text::GlyphCache,
        &mut unbound_icons::IconAtlas,
        u64,
    ) {
        (
            self.app_ctx,
            self.text_engine,
            self.glyph_cache,
            self.icon_atlas,
            self.atlas_clock,
        )
    }

    pub fn push_atlas_uploads(&mut self, uploads: impl IntoIterator<Item = AtlasUpload>) {
        self.extra_atlas_uploads.extend(uploads);
    }

    #[must_use]
    pub fn i18n(&self) -> core::cell::Ref<'_, I18nBundle> {
        self.i18n.borrow()
    }

    #[must_use]
    pub fn t(&self, key: &str) -> String {
        self.i18n.borrow().t(key).to_owned()
    }

    #[must_use]
    pub fn t_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.i18n.borrow().format(key, args)
    }

    #[must_use]
    pub fn t_plural(&self, key: &str, count: usize) -> String {
        self.i18n.borrow().format_plural(key, count)
    }

    #[must_use]
    pub fn world(&self) -> &UiWorld {
        self.world
    }

    #[must_use]
    pub fn widget_live_rect(&self, key: u64) -> Option<Rect> {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        let node_id = self.node_keys.get(&effective_key).copied()?;
        let node = self.world.get(node_id)?;
        let mut rect = node.world_rect;
        if !node.state.contains(unbound_world::NodeState::PORTAL) {
            let mut scroll_offset = Vec2::ZERO;
            let store = self.widget_state.borrow();
            let mut cur = node.parent;
            if cur != node_id {
                while let Some(anc) = self.world.get(cur) {
                    if anc.desc.has(NodeFlags::SCROLL_X) || anc.desc.has(NodeFlags::SCROLL_Y) {
                        if let Some(scroll_key) =
                            self.pending.iter().find_map(|entry| match &entry.spec {
                                WidgetSpec::ScrollScopeBegin(spec) if entry.node == cur => {
                                    Some(spec.scroll_key)
                                }
                                _ => None,
                            })
                        {
                            if let Some(st) = store.get::<unbound_widgets::ScrollState>(scroll_key)
                            {
                                scroll_offset += st.offset();
                            }
                        }
                    }
                    if anc.state.contains(unbound_world::NodeState::PORTAL) || anc.parent == cur {
                        break;
                    }
                    cur = anc.parent;
                }
            }
            rect.origin -= scroll_offset;
        }
        Some(rect)
    }

    #[must_use]
    pub fn widget_rect(&self, key: u64) -> Option<Rect> {
        if let Some(rect) = self.widget_live_rect(key) {
            return Some(rect);
        }
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        live_sub_widget_rect(self.sub_widget_rects, self.layout_revision, effective_key)
            .or_else(|| live_sub_widget_rect(self.sub_widget_rects, self.layout_revision, key))
    }

    #[must_use]
    pub fn widget_live_clipped_rect(&self, key: u64) -> Option<Rect> {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        let node_id = self.node_keys.get(&effective_key).copied()?;
        let node = self.world.get(node_id)?;
        let mut rect = node.world_rect;
        if rect.is_empty() {
            return None;
        }
        if !node.state.contains(unbound_world::NodeState::PORTAL) {
            let store = self.widget_state.borrow();
            let mut cur = node.parent;
            if cur != node_id {
                while let Some(anc) = self.world.get(cur) {
                    let is_scroll =
                        anc.desc.has(NodeFlags::SCROLL_X) || anc.desc.has(NodeFlags::SCROLL_Y);
                    if is_scroll {
                        let scroll_key = self
                            .pending
                            .iter()
                            .find_map(|entry| match &entry.spec {
                                WidgetSpec::ScrollScopeBegin(spec) if entry.node == cur => {
                                    Some(spec.scroll_key)
                                }
                                _ => None,
                            })
                            .or_else(|| (anc.desc.key != 0).then_some(anc.desc.key));
                        if let Some(scroll_key) = scroll_key
                            && let Some(st) = store.get::<unbound_widgets::ScrollState>(scroll_key)
                        {
                            rect.origin -= st.offset();
                        }
                    }
                    if is_scroll || anc.desc.has(NodeFlags::CLIP) {
                        rect = rect.intersect(&anc.world_rect);
                        if rect.is_empty() {
                            return None;
                        }
                    }
                    if anc.state.contains(unbound_world::NodeState::PORTAL) || anc.parent == cur {
                        break;
                    }
                    cur = anc.parent;
                }
            }
        }
        Some(rect)
    }

    #[must_use]
    pub fn widget_clipped_rect(&self, key: u64) -> Option<Rect> {
        if let Some(rect) = self.widget_live_clipped_rect(key) {
            return Some(rect);
        }
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        live_sub_widget_rect(self.sub_widget_rects, self.layout_revision, effective_key)
            .or_else(|| live_sub_widget_rect(self.sub_widget_rects, self.layout_revision, key))
            .filter(|r| !r.is_empty())
    }

    pub fn register_pointer_target_context(&mut self, node: u64, target: PointerTargetContext) {
        self.pointer_target_contexts.insert(node, target);
    }

    pub fn use_state<T: Default + Send + Sync + 'static>(&mut self, key: u64) -> RefMut<'_, T> {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        RefMut::map(self.widget_state.borrow_mut(), |store| {
            store.use_state(effective_key)
        })
    }

    fn resolve_output_icons(&mut self, owner_key: u64, output: &mut WidgetOutput) {
        if output.icons.is_empty() && output.overlays.iter().all(|ov| ov.icons.is_empty()) {
            return;
        }
        let scale = self.ctx.effective_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: self.text_engine,
            cache: self.glyph_cache,
            atlas_clock: self.atlas_clock,
            raster_scale: scale,
            caret_blink_visible: true,
        };
        let parent_transform = (self.collector.active_transform_index() != 0)
            .then(|| self.collector.active_transform());
        resolve_widget_output_icons(
            output,
            self.icon_atlas,
            &mut text_ctx,
            &mut self.collector.transforms,
            Some((
                owner_key,
                self.icon_motions,
                parent_transform,
                self.ctx.motion_policy,
            )),
            scale,
            self.ctx.theme == ThemeKind::HighContrast,
        );
    }

    #[must_use]
    pub fn take_text_arena_bufs(&mut self) -> (String, Vec<TextHitSpan>) {
        self.frame_text_arena.take_bufs()
    }

    pub fn set_frame_text_arena(
        &mut self,
        text: String,
        spans: Vec<TextHitSpan>,
        clip_aabbs: Vec<[f32; 4]>,
    ) {
        self.frame_text_arena
            .extend_from_bufs(text, spans, clip_aabbs);
    }

    pub fn push_with_compare_diff(
        &mut self,
        key: u64,
        mut output: WidgetOutput,
        compare_diff_params: Vec<unbound_gpu::GpuCompareDiffParams>,
    ) {
        if !compare_diff_params.is_empty() {
            let compare_base = u32::try_from(self.compare_diff_params.len()).unwrap_or(u32::MAX);
            if compare_base != 0 {
                for payload in &mut output.payloads {
                    if let Some(idx) = payload.image_compare_diff_idx() {
                        *payload = payload.with_compare_diff_idx(idx.saturating_add(compare_base));
                    }
                }
                for overlay in &mut output.overlays {
                    for payload in &mut overlay.payloads {
                        if let Some(idx) = payload.image_compare_diff_idx() {
                            *payload =
                                payload.with_compare_diff_idx(idx.saturating_add(compare_base));
                        }
                    }
                }
            }
            self.compare_diff_params.extend(compare_diff_params);
        }
        self.push(key, output);
    }

    pub fn push(&mut self, key: u64, mut output: WidgetOutput) {
        if self.in_tooltip_overlay {
            output.hit = None;
            output.sub_hits.clear();
            output.focusable = false;
        }
        self.resolve_output_icons(key, &mut output);
        if self.pending.is_empty() && !self.memo_cache.is_capturing() {
            self.collector
                .set_active_z_guard(Some((self.z_base, z_band_for_base(self.z_base))));
            self.collector.push(key, output);
            self.collector.set_active_z_guard(None);
        } else {
            self.pending.push(PendingWidget {
                key,
                node: self.parent,
                spec: WidgetSpec::RawOutput(Box::new(output)),
                z_base: self.z_base,
                depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
            });
        }
    }

    #[must_use]
    pub fn is_tree_row_label_truncated(&self, tree_key: u64, row_key: u64) -> bool {
        let effective_key = self.scoped_key(tree_key);
        self.widget_state
            .borrow()
            .get::<TreeViewScrollSync>(effective_key)
            .is_some_and(|sync| sync.truncated_row_labels.contains(&row_key))
    }

    pub fn drag_proxy(
        &mut self,
        key: u64,
        proxy: &unbound_widgets::DockDragProxy,
        tokens: unbound_widgets::DockOverlayTokens,
        label_glyphs: &[unbound_text::GlyphQuad],
    ) {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        let proxy_z = (PORTAL_Z_BASE as u16).saturating_add(420);
        let bounds = Rect::new(0.0, 0.0, self.ctx.viewport.x, self.ctx.viewport.y);
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: self.text_engine,
            cache: self.glyph_cache,
            atlas_clock: self.atlas_clock,
            raster_scale: self.ctx.effective_scale,
            caret_blink_visible: true,
        };
        let mut output = unbound_widgets::emit_drag_proxy_with_text(
            proxy,
            bounds,
            tokens,
            label_glyphs,
            Some(&mut text_ctx),
            proxy_z,
        );
        output.hit = None;
        output.sub_hits.clear();
        output.focusable = false;
        output.a11y = None;
        self.resolve_output_icons(effective_key, &mut output);
        if !output.primitives.is_empty() {
            self.collector.push(effective_key, output);
        }
    }

    pub fn declare_semantics(&mut self, key: u64, intent: SemanticIntent) {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        self.memo_cache
            .record_semantic_intent(effective_key, &intent);
        self.semantic_intents.insert(effective_key, intent);
    }

    pub fn declare_semantic(&mut self, key: u64, role: Role, label: impl Into<String>) {
        self.declare_semantics(key, SemanticIntent::new(role, label));
    }

    pub fn register_semantic_region(&mut self, mut region: SemanticRegion) {
        if !self.key_scope.is_root() && region.key != 0 {
            region.key = self.key_scope.key(region.key);
        }
        self.semantic_regions.push((Some(self.parent), region));
    }

    pub fn scope<R>(
        &mut self,
        discriminator: impl KeyDiscriminator,
        build: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let prev_scope = self.key_scope;
        self.key_scope = self.key_scope.scope(discriminator);
        let result = build(self);
        self.key_scope = prev_scope;
        result
    }

    pub fn unscoped<R>(&mut self, build: impl FnOnce(&mut Self) -> R) -> R {
        let prev_scope = self.key_scope;
        self.key_scope = KeyScope::root();
        let result = build(self);
        self.key_scope = prev_scope;
        result
    }

    #[must_use]
    pub fn current_scope(&self) -> u64 {
        self.key_scope.raw()
    }

    #[must_use]
    pub fn scoped_key(&self, discriminator: impl KeyDiscriminator) -> u64 {
        self.key_scope.key(discriminator)
    }

    pub fn on_click<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        action: A,
    ) {
        self.bind_action(key, action);
    }

    pub fn button_action<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        desc: ButtonDesc,
        action: A,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let node = self.button(raw_key, desc);
        let actual_key = self.world.get(node).map_or(raw_key, |n| n.desc.key);
        self.widget_state
            .borrow_mut()
            .insert_state(actual_key, action);
        self.bound_action_keys.insert(actual_key);
        node
    }

    pub fn icon_button_action<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        desc: unbound_widgets::IconButtonDesc,
        action: A,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let node = self.icon_button(raw_key, desc);
        let actual_key = self.world.get(node).map_or(raw_key, |n| n.desc.key);
        self.widget_state
            .borrow_mut()
            .insert_state(actual_key, action);
        self.bound_action_keys.insert(actual_key);
        node
    }

    pub fn color_swatch_action<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        desc: unbound_widgets::ColorSwatchDesc,
        action: A,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let node = self.color_swatch(raw_key, desc);
        let actual_key = self.world.get(node).map_or(raw_key, |n| n.desc.key);
        self.widget_state
            .borrow_mut()
            .insert_state(actual_key, action);
        node
    }

    pub fn push_with_capacity(
        &mut self,
        key: u64,
        mut output: WidgetOutput,
        reserved_slots: usize,
    ) {
        self.resolve_output_icons(key, &mut output);
        self.collector
            .push_with_capacity(key, output, reserved_slots);
    }

    pub fn title_bar(&mut self, title: impl Into<String>) -> NodeId {
        self.title_bar_with(unbound_widgets::TitleBarDesc::new(title))
    }

    pub fn title_bar_with(&mut self, desc: unbound_widgets::TitleBarDesc) -> NodeId {
        self.title_bar_custom(desc, TitleBarSlots::default())
    }

    #[track_caller]
    pub fn title_bar_custom(
        &mut self,
        desc: unbound_widgets::TitleBarDesc,
        slots: TitleBarSlots<'_>,
    ) -> NodeId {
        let is_maximized = desc.resolve_maximized(self.ctx.window_maximized);
        let focused = self.ctx.window_focused;
        let backdrop_active = self.ctx.backdrop_active;
        let caption_labels = if desc.has_custom_caption_labels() {
            desc.caption_labels
        } else {
            unbound_widgets::WindowCaptionLabels::for_locale(self.ctx.locale)
        };
        let caption = desc
            .caption_buttons(focused)
            .maximized(is_maximized)
            .labels(caption_labels);
        let root_key = desc.id;
        self.register_title_bar_binding_with_caption_width(
            root_key,
            desc.minimize_id,
            desc.maximize_id,
            desc.close_id,
            desc.software_drag,
            i32::from(unbound_widgets::title_bar::TITLE_BAR_CHROME_Z),
            desc.height,
            caption.total_width(),
        );
        let mut bar_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .height(Dim::px(desc.height))
            .align(unbound_abi::Align::Center)
            .gap(8.0);
        bar_desc.flex_shrink = 0.0;
        bar_desc.min_height = Dim::px(desc.height);
        self.container(root_key, bar_desc, |bar| {
            bar.world.set_debug_meta_if_absent(
                bar.parent,
                NodeDebugMeta::new("TitleBar").with_role_name("TitleBar"),
            );
            let chrome_desc = RawNodeDesc::container()
                .absolute()
                .inset(unbound_abi::Edges::all(0.0))
                .width(Dim::percent(100.0))
                .height(Dim::px(desc.height));
            let theme_lut = unbound_theme::ThemeLut::from_palette(
                unbound_theme::ThemeSet::default_set().palette(bar.ctx.theme),
            );
            bar.add_with_layout(
                mix_key(root_key, 1),
                chrome_desc,
                unbound_widgets::TitleBarChrome::from_desc_with_backdrop(
                    &desc,
                    focused,
                    backdrop_active,
                )
                .with_theme_lut(&theme_lut),
            );
            let left_padding = if !desc.show_bottom_divider && !desc.show_title {
                4.0
            } else {
                12.0
            };
            let mut left_desc = RawNodeDesc::container()
                .row()
                .align(unbound_abi::Align::Center)
                .padding(unbound_abi::Edges::trbl(left_padding, 0.0, 0.0, 0.0))
                .gap(8.0)
                .flags(unbound_abi::NodeFlags::CLIP)
                .flex_grow(1.0);
            left_desc.min_width = Dim::px(68.0);
            bar.container(mix_key(root_key, 2), left_desc, |left| {
                if let Some(build_leading) = slots.leading {
                    let mut leading_desc = RawNodeDesc::container()
                        .row()
                        .align(unbound_abi::Align::Center)
                        .gap(8.0);
                    leading_desc.flex_shrink = 0.0;
                    let leading_key = mix_key(root_key, 9);
                    left.container(leading_key, leading_desc, |slot_ui| {
                        slot_ui.attach_title_bar_slot_shield(leading_key);
                        build_leading(slot_ui);
                    });
                }
                if desc.show_title {
                    if !desc.title.is_empty() {
                        let mut style = TextStyle::sized(13.0);
                        style.weight = 600;
                        let tone = if focused {
                            unbound_theme::Token::TEXT_PRIMARY
                        } else {
                            unbound_theme::Token::TEXT_DISABLED
                        };
                        left.text_inline_with_overflow_shrink(
                            mix_key(root_key, 3),
                            desc.title,
                            style,
                            tone,
                            TextOverflow::Ellipsis,
                            1.0,
                        );
                    }
                    if let Some(subtitle) = desc.subtitle.filter(|s| !s.is_empty()) {
                        let style = TextStyle::sized(11.5);
                        let tone = if focused {
                            unbound_theme::Token::TEXT_SECONDARY
                        } else {
                            unbound_theme::Token::TEXT_DISABLED
                        };
                        left.text_inline_with_overflow_shrink(
                            mix_key(root_key, 8),
                            subtitle,
                            style,
                            tone,
                            TextOverflow::Ellipsis,
                            2.0,
                        );
                    }
                }
                if let Some(build_left) = slots.left {
                    let mut left_slot_desc = RawNodeDesc::container()
                        .row()
                        .align(unbound_abi::Align::Center)
                        .gap(8.0)
                        .flags(unbound_abi::NodeFlags::CLIP);
                    left_slot_desc.min_width = Dim::px(0.0);
                    let left_slot_key = mix_key(root_key, 10);
                    left.container(left_slot_key, left_slot_desc, |slot_ui| {
                        slot_ui.attach_title_bar_slot_shield(left_slot_key);
                        build_left(slot_ui);
                    });
                }
            });
            if let Some(build_center) = slots.center {
                let mut center_desc = RawNodeDesc::container()
                    .row()
                    .align(unbound_abi::Align::Center)
                    .gap(8.0)
                    .flags(unbound_abi::NodeFlags::CLIP);
                center_desc.min_width = Dim::px(0.0);
                let center_key = mix_key(root_key, 4);
                bar.container(center_key, center_desc, |slot_ui| {
                    slot_ui.attach_title_bar_slot_shield(center_key);
                    build_center(slot_ui);
                });
            }
            let caption_min_w = caption.total_width();
            let mut right_desc = RawNodeDesc::container()
                .row()
                .align(unbound_abi::Align::Center)
                .justify(unbound_abi::Justify::FlexEnd)
                .gap(8.0)
                .flex_grow(1.0);
            right_desc.min_width = Dim::px(caption_min_w);
            bar.container(mix_key(root_key, 5), right_desc, |right| {
                if let Some(build_actions) = slots.actions {
                    let mut actions_desc = RawNodeDesc::container()
                        .row()
                        .align(unbound_abi::Align::Center)
                        .gap(8.0)
                        .flags(unbound_abi::NodeFlags::CLIP);
                    actions_desc.min_width = Dim::px(0.0);
                    let actions_key = mix_key(root_key, 6);
                    right.container(actions_key, actions_desc, |slot_ui| {
                        slot_ui.attach_title_bar_slot_shield(actions_key);
                        build_actions(slot_ui);
                    });
                }
                right.window_caption_buttons(mix_key(root_key, 7), caption);
            });
            if let Some(build_center_in_window) = slots.center_in_window {
                let overlay_desc = RawNodeDesc::container()
                    .absolute()
                    .inset(unbound_abi::Edges::all(0.0))
                    .row()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(desc.height))
                    .align(unbound_abi::Align::Center)
                    .justify(unbound_abi::Justify::Center);
                bar.container(mix_key(root_key, 11), overlay_desc, |overlay| {
                    let mut center_desc = RawNodeDesc::container()
                        .row()
                        .align(unbound_abi::Align::Center)
                        .gap(8.0)
                        .flags(unbound_abi::NodeFlags::CLIP);
                    center_desc.min_width = Dim::px(0.0);
                    center_desc.flex_shrink = 0.0;
                    let center_key = mix_key(root_key, 12);
                    overlay.container(center_key, center_desc, |slot_ui| {
                        slot_ui.attach_title_bar_slot_shield(center_key);
                        build_center_in_window(slot_ui);
                    });
                });
            }
        })
    }

    fn attach_title_bar_slot_shield(&mut self, fallback_key: u64) {
        let node = self.parent;
        let effective_key = self
            .world
            .get(node)
            .map(|data| data.desc.key)
            .filter(|&k| k != 0)
            .unwrap_or(fallback_key);
        self.memo_cache.record_title_bar_slot_shield(effective_key);
        self.title_bar_slot_shields.insert(effective_key);
        self.pending.push(PendingWidget {
            key: effective_key,
            node,
            spec: WidgetSpec::TitleBarSlotShield,
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
    }

    #[track_caller]
    pub fn window_caption_buttons(
        &mut self,
        key: u64,
        desc: unbound_widgets::WindowCaptionButtons,
    ) -> NodeId {
        let caption_w = desc.total_width().max(0.0);
        for binding in self.title_bar_bindings.values_mut() {
            if binding.minimize_id == desc.minimize_id
                && binding.maximize_id == desc.maximize_id
                && binding.close_id == desc.close_id
            {
                binding.caption_buttons_width = caption_w;
            }
        }
        let window_maximized = self.ctx.window_maximized;
        let mut caption_row_desc = RawNodeDesc::container()
            .row()
            .align(unbound_abi::Align::Center)
            .gap(0.0);
        caption_row_desc.flex_shrink = 0.0;
        self.container(key, caption_row_desc, |btns| {
            for (button_id, widget) in desc.buttons(window_maximized) {
                btns.add_with_layout(
                    button_id,
                    RawNodeDesc::container()
                        .width(Dim::px(desc.button_width))
                        .height(Dim::px(desc.height)),
                    widget,
                );
            }
        })
    }

    #[track_caller]
    pub fn grid(&mut self, key: u64, columns: &[Dim], build: impl FnOnce(&mut Self)) -> NodeId {
        let desc = RawNodeDesc::container()
            .display(unbound_abi::Display::Grid)
            .grid_columns(columns)
            .gap(8.0);
        self.container(key, desc, build)
    }

    fn derive_reserved_key(&self, base: u64) -> u64 {
        let mut salt = 1u64;
        loop {
            let candidate = mix_key(base, salt);
            if candidate != 0 && candidate != ROOT && !self.seen_keys.contains(&candidate) {
                return candidate;
            }
            salt = salt.wrapping_add(1);
        }
    }

    pub(crate) fn reconcile_node(
        &mut self,
        key: u64,
        mut desc: RawNodeDesc,
        loc: &'static core::panic::Location<'static>,
    ) -> (u64, NodeId) {
        let mut effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        if effective_key == 0 {
            if let Some(frame) = self.memo_cache.top_frame_mut() {
                frame.local_seq = frame.local_seq.wrapping_add(1);
                let memo_key = frame.memo_key;
                let seq = frame.local_seq;
                let auto_key = mix_key(memo_key, seq ^ 0x4D45_4D4F_0000_0000);
                effective_key = if auto_key == 0 || auto_key == ROOT {
                    self.derive_reserved_key(mix_key(memo_key, seq))
                } else {
                    auto_key
                };
            }
        }
        if effective_key == ROOT {
            effective_key = self.derive_reserved_key(mix_key(effective_key, 0x9E37_79B9_7F4A_7C15));
        }
        if effective_key != 0 && !self.seen_keys.insert(effective_key) {
            let parent_key = self
                .world
                .get(self.parent)
                .map_or(0, |parent_node| parent_node.desc.key);
            let mut salt = 1u64;
            loop {
                let candidate = mix_key(
                    effective_key ^ parent_key.rotate_left(13),
                    salt.wrapping_add(0x517C_C1B7_2722_0A95),
                );
                if candidate != 0 && self.seen_keys.insert(candidate) {
                    effective_key = candidate;
                    break;
                }
                salt = salt.wrapping_add(1);
            }
        }
        if effective_key != 0 {
            self.memo_cache.record_seen_key(effective_key);
        }
        desc.key = effective_key;
        if effective_key != 0 {
            if let Some(&existing) = self.node_keys.get(&effective_key) {
                if let Some(node_data) = self.world.get(existing) {
                    if node_data.parent == self.parent {
                        self.world.set_desc(existing, desc);
                        self.declared_children
                            .entry(self.parent)
                            .or_default()
                            .push(existing);
                        return (effective_key, existing);
                    } else {
                        self.world.remove(existing);
                    }
                }
            }
        }
        let node = self.world.insert(self.parent, desc, loc);
        self.declared_children
            .entry(self.parent)
            .or_default()
            .push(node);
        if effective_key != 0 {
            self.node_keys.insert(effective_key, node);
        } else {
            self.ephemeral_nodes.push(node);
        }
        (effective_key, node)
    }

    #[track_caller]
    pub fn named_container(
        &mut self,
        key: u64,
        meta: NodeDebugMeta,
        desc: RawNodeDesc,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let node = self.container(key, desc, build);
        self.world.set_debug_meta(node, meta);
        node
    }

    pub fn set_node_debug_meta(&mut self, key: u64, meta: NodeDebugMeta) {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        if let Some(&node) = self.node_keys.get(&effective_key) {
            self.world.set_debug_meta(node, meta);
        } else if effective_key != key {
            if let Some(&node) = self.node_keys.get(&key) {
                self.world.set_debug_meta(node, meta);
            }
        }
    }

    pub fn annotate_current_node(&mut self, meta: NodeDebugMeta) {
        let current = self.parent;
        self.world.set_debug_meta(current, meta);
    }

    #[track_caller]
    #[inline]
    pub fn container_semantic(
        &mut self,
        key: u64,
        desc: RawNodeDesc,
        intent: SemanticIntent,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let caller = core::panic::Location::caller();
        let mut build = Some(build);
        let node = self.container_dyn(key, desc, caller, &mut |ui| {
            if let Some(f) = build.take() {
                f(ui);
            }
        });
        let actual_key = self.world.get(node).map_or(key, |n| n.desc.key);
        if actual_key != 0 {
            self.memo_cache.record_semantic_intent(actual_key, &intent);
            self.semantic_intents.insert(actual_key, intent);
        }
        node
    }

    #[track_caller]
    #[inline]
    pub fn landmark(
        &mut self,
        key: u64,
        role: Role,
        label: impl Into<String>,
        desc: RawNodeDesc,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let caller = core::panic::Location::caller();
        let mut build = Some(build);
        let node = self.container_dyn(key, desc, caller, &mut |ui| {
            if let Some(f) = build.take() {
                f(ui);
            }
        });
        let actual_key = self.world.get(node).map_or(key, |n| n.desc.key);
        if actual_key != 0 {
            let intent = SemanticIntent::new(role, label);
            self.memo_cache.record_semantic_intent(actual_key, &intent);
            self.semantic_intents.insert(actual_key, intent);
        }
        node
    }

    pub(crate) fn container_dyn(
        &mut self,
        key: u64,
        desc: RawNodeDesc,
        caller: &'static core::panic::Location<'static>,
        build: &mut dyn FnMut(&mut Self),
    ) -> NodeId {
        let fill_color = desc.resolved_fill_color();
        let border_color = desc.resolved_border_color();
        let has_surface = fill_color.is_visible()
            || (desc.border_width > 0.0 && border_color.is_visible())
            || desc.shadow_blur > 0.0;
        let is_interactive = desc.has(NodeFlags::INTERACTIVE);
        let is_focusable = desc.has(NodeFlags::FOCUSABLE);
        let pointer_through = desc.has(NodeFlags::POINTER_THROUGH);
        let next_z_base = if desc.z_index >= PORTAL_Z_BASE {
            u16::try_from(desc.z_index)
                .unwrap_or(u16::MAX)
                .max(self.z_base)
        } else {
            self.z_base
        };
        let sub_portal_z = if desc.z_index > 0 && desc.z_index < PORTAL_Z_BASE {
            u16::try_from(desc.z_index).unwrap_or(0)
        } else {
            0
        };
        let base_depth_z = container_depth_z_offset(next_z_base, self.depth);
        let (depth_z, surface_depth_z) = if i32::from(next_z_base) >= PORTAL_Z_BASE {
            let clamped = base_depth_z.saturating_add(sub_portal_z).min(52);
            (clamped, clamped)
        } else {
            let d = base_depth_z
                .saturating_add(sub_portal_z)
                .min(LayerTier::FLOW_MAX);
            (d, d.min(680))
        };
        let has_clip = desc.has(NodeFlags::CLIP);
        let clip_kind = if desc.has(NodeFlags::SCROLL_X) || desc.has(NodeFlags::SCROLL_Y) {
            unbound_widgets::ClipKind::ScrollViewport
        } else {
            unbound_widgets::ClipKind::Layout
        };
        let has_transform = raw_transform_to_affine(desc.transform).is_some();
        let (effective_key, node) = self.reconcile_node(key, desc, caller);
        if has_transform {
            self.pending.push(PendingWidget {
                key: 0,
                node,
                spec: WidgetSpec::TransformScopeBegin {
                    transform: desc.transform,
                },
                z_base: next_z_base,
                depth_z: container_depth_z_offset(next_z_base, self.depth.saturating_sub(1)),
            });
        }
        let declared_cursor = cursor_kind_from_node_icon(desc.resolved_cursor_icon());
        let is_portal_scrim = has_surface
            && !pointer_through
            && i32::from(next_z_base) >= PORTAL_Z_BASE
            && fill_color == unbound_abi::FillColor::Token(unbound_theme::Token::SCRIM.raw());
        let hit_scrim = is_portal_scrim && !is_interactive;
        let receive_ancestor_hover = desc.has(NodeFlags::RECEIVE_ANCESTOR_HOVER);
        let is_portal_barrier =
            desc.has(NodeFlags::PORTAL_ROOT) || !self.owner_scope_stack.is_empty();
        let has_bound_action =
            effective_key != 0 && self.bound_action_keys.contains(&effective_key);
        let emits_interactive_hit = (is_interactive
            || is_focusable
            || declared_cursor.is_some()
            || (has_bound_action && !pointer_through))
            && effective_key != 0;
        if emits_interactive_hit {
            let hit_local_z = if is_portal_scrim { 1 } else { depth_z };
            self.pending.push(PendingWidget {
                key: effective_key,
                node,
                spec: WidgetSpec::InteractiveHit {
                    local_z_offset: hit_local_z,
                    cursor: declared_cursor.unwrap_or(CursorKind::Pointer),
                    receive_ancestor_hover,
                    block_ancestor_hover: is_portal_barrier,
                    focusable: is_focusable,
                    focus_radius: desc.radius[0],
                },
                z_base: next_z_base,
                depth_z: container_depth_z_offset(next_z_base, self.depth.saturating_sub(1)),
            });
        } else if has_surface && !pointer_through && !hit_scrim && desc.opacity > 0.0 {
            let barrier_key = if effective_key != 0 {
                effective_key
            } else {
                mix_key(
                    0x5355_5246_4143_4542,
                    (u64::from(self.depth) << 32) | (self.pending.len() as u64 + 1),
                )
            };
            self.pending.push(PendingWidget {
                key: barrier_key,
                node,
                spec: WidgetSpec::InteractiveHit {
                    local_z_offset: surface_depth_z,
                    cursor: CursorKind::Default,
                    receive_ancestor_hover: false,
                    block_ancestor_hover: is_portal_barrier,
                    focusable: false,
                    focus_radius: 0.0,
                },
                z_base: next_z_base,
                depth_z: container_depth_z_offset(next_z_base, self.depth.saturating_sub(1)),
            });
        }
        if has_surface {
            let surface_local_z = if is_portal_scrim { 1 } else { surface_depth_z };
            self.pending.push(PendingWidget {
                key: effective_key
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    .wrapping_add(1),
                node,
                spec: WidgetSpec::BoxSurface {
                    fill: fill_color,
                    border: border_color,
                    border_width: desc.border_width,
                    radii: desc.radius,
                    shadow_blur: desc.shadow_blur,
                    opacity: desc.opacity,
                    local_z_offset: surface_local_z,
                    hit_scrim,
                },
                z_base: next_z_base,
                depth_z: container_depth_z_offset(next_z_base, self.depth.saturating_sub(1)),
            });
        }
        if has_clip {
            self.pending.push(PendingWidget {
                key: 0,
                node,
                spec: WidgetSpec::ClipScopeBegin {
                    radii: desc.radius,
                    kind: clip_kind,
                },
                z_base: next_z_base,
                depth_z: container_depth_z_offset(next_z_base, self.depth.saturating_sub(1)),
            });
        }
        let parent = core::mem::replace(&mut self.parent, node);
        let prev_depth = self.depth;
        let prev_z_base = self.z_base;
        let min_child_depth = if i32::from(next_z_base) >= PORTAL_Z_BASE && sub_portal_z > 0 {
            depth_z.saturating_sub(4).div_ceil(2).saturating_add(1)
        } else {
            0
        };
        self.depth = self.depth.saturating_add(1).max(min_child_depth);
        self.z_base = next_z_base;
        build(self);
        if has_clip {
            self.pending.push(PendingWidget {
                key: 0,
                node,
                spec: WidgetSpec::ClipScopeEnd,
                z_base: next_z_base,
                depth_z: container_depth_z_offset(next_z_base, self.depth.saturating_sub(1)),
            });
        }
        self.emit_node_outline_if_visible(effective_key, node, &desc, next_z_base);
        if has_transform {
            self.pending.push(PendingWidget {
                key: 0,
                node,
                spec: WidgetSpec::TransformScopeEnd,
                z_base: next_z_base,
                depth_z: container_depth_z_offset(next_z_base, self.depth.saturating_sub(1)),
            });
        }
        self.depth = prev_depth;
        self.z_base = prev_z_base;
        self.parent = parent;
        node
    }

    #[track_caller]
    #[inline]
    pub fn memo(&mut self, key: u64, generation: u64, build: impl FnOnce(&mut Self)) -> bool {
        let mut build = Some(build);
        self.memo_dyn(key, generation, &mut |ui| {
            if let Some(f) = build.take() {
                f(ui);
            }
        })
    }

    fn memo_dyn(&mut self, key: u64, generation: u64, build: &mut dyn FnMut(&mut Self)) -> bool {
        let mut effective_memo_key = self.scoped_key(key);
        if effective_memo_key == 0 || effective_memo_key == ROOT {
            effective_memo_key = mix_key(
                self.key_scope.raw() ^ 0x4D45_4D4F_524F_4F54,
                key ^ 0x9E37_79B9_7F4A_7C15,
            );
        }

        let current_context_stamp = MemoContextStamp::capture(
            self.parent,
            self.depth,
            self.z_base,
            self.key_scope,
            self.in_tooltip_overlay,
            &self.ctx,
        );
        let duplicate_in_pass = self.memo_cache.seen_in_pass(effective_memo_key);

        let can_hit = !self.ctx.force
            && !duplicate_in_pass
            && self
                .memo_cache
                .get(effective_memo_key)
                .is_some_and(|entry| {
                    if !entry.cacheable
                        || entry.generation != generation
                        || entry.context_stamp != current_context_stamp
                        || entry.interaction_stamp.has_active_interaction()
                    {
                        return false;
                    }
                    let current_interaction = MemoInteractionStamp::capture(
                        &self.ctx,
                        self.active_managed_tooltip_anchor,
                        &entry.subtree_key_set,
                    );
                    if current_interaction.has_active_interaction() {
                        return false;
                    }
                    if !entry.root_nodes.iter().all(|&node_id| {
                        self.world
                            .get(node_id)
                            .is_some_and(|node| node.parent == self.parent)
                    }) {
                        return false;
                    }
                    entry
                        .subtree_keys
                        .iter()
                        .all(|subtree_key| !self.seen_keys.contains(subtree_key))
                });

        if can_hit {
            let mut state_store = self.widget_state.borrow_mut();
            let mut targets = memo::MemoReplayTargets {
                parent: self.parent,
                seen_keys: self.seen_keys,
                declared_children: self.declared_children,
                pending: self.pending,
                widget_state: &mut state_store,
                semantic_intents: self.semantic_intents,
                semantic_regions: self.semantic_regions,
                scope_shortcut_contexts: self.scope_shortcut_contexts,
                managed_tooltip_anchors: self.managed_tooltip_anchors,
                title_bar_slot_shields: self.title_bar_slot_shields,
            };
            if self.memo_cache.replay_hit(effective_memo_key, &mut targets) {
                return true;
            }
        }

        let impure_before = self.capture_impure_snapshot();
        let saved_animation_demand = std::mem::take(&mut *self.animation_demand.borrow_mut());
        let saved_camera_override = self.canvas_camera_override.take();
        let saved_devtools_inset = self.devtools_top_inset_hint.take();

        let saved_parent = self.parent;
        let saved_pending_len = self.pending.len();
        let saved_root_children_len = self
            .declared_children
            .get(&saved_parent)
            .map_or(0, Vec::len);
        let saved_semantic_regions_len = self.semantic_regions.len();
        let state_touch_start = self.widget_state.borrow_mut().begin_touch_capture();
        let capture_mark = self.memo_cache.begin_capture(effective_memo_key);

        build(self);

        let retained_state_keys = self
            .widget_state
            .borrow_mut()
            .end_touch_capture(state_touch_start);
        let subtree_animation_demand = std::mem::replace(
            &mut *self.animation_demand.borrow_mut(),
            saved_animation_demand,
        );
        let subtree_has_animation_demand = subtree_animation_demand.has_any();
        if subtree_has_animation_demand {
            self.animation_demand
                .borrow_mut()
                .merge_from(&subtree_animation_demand);
        }
        let camera_mutated = self.canvas_camera_override.is_some();
        if !camera_mutated {
            self.canvas_camera_override = saved_camera_override;
        }
        let devtools_inset_mutated = self.devtools_top_inset_hint.is_some();
        if !devtools_inset_mutated {
            self.devtools_top_inset_hint = saved_devtools_inset;
        }

        let impure_after = self.capture_impure_snapshot();
        let is_impure = impure_before != impure_after
            || subtree_has_animation_demand
            || camera_mutated
            || devtools_inset_mutated
            || self.parent != saved_parent;

        if duplicate_in_pass || is_impure {
            self.memo_cache
                .finish_bail(effective_memo_key, !duplicate_in_pass);
            return false;
        }

        let root_nodes =
            self.declared_children
                .get(&saved_parent)
                .map_or_else(Vec::new, |children| {
                    let start = saved_root_children_len.min(children.len());
                    children[start..].to_vec()
                });
        let pending_start = saved_pending_len.min(self.pending.len());
        let pending_widgets = self.pending[pending_start..].to_vec();
        let regions_start = saved_semantic_regions_len.min(self.semantic_regions.len());
        let semantic_regions = self.semantic_regions[regions_start..].to_vec();

        self.memo_cache.finish_capture(
            capture_mark,
            memo::MemoCaptureCommit {
                effective_memo_key,
                generation,
                context_stamp: current_context_stamp,
                root_nodes,
                pending_widgets,
                retained_state_keys,
                semantic_regions,
            },
            &self.ctx,
            self.active_managed_tooltip_anchor,
        );
        false
    }

    fn capture_impure_snapshot(&self) -> MemoImpureSnapshot {
        MemoImpureSnapshot {
            declared_overlays_len: self.declared_overlays.len(),
            overlay_pending_ranges_len: self.overlay_pending_ranges.len(),
            workspace_pending_ranges_len: self.workspace_pending_ranges.len(),
            pending_flyout_placements_len: self.pending_flyout_placements.len(),
            pending_resizable_modals_len: self.pending_resizable_modals.len(),
            avoidance_exclusion_zones_len: self.avoidance_exclusion_zones.len(),
            window_content_overlay_active: self
                .window_content_overlay
                .active()
                .map(|entry| entry.key),
            title_bar_bindings_len: self.title_bar_bindings.len(),
            title_bar_binding_seq: *self.title_bar_binding_seq,
            form_bindings_seq: self.form_bindings.mutation_seq(),
            registered_selects_len: self.registered_selects.len(),
            active_select_popups_len: self.active_select_popups.len(),
            registered_path_pickers_len: self.registered_path_pickers.len(),
            path_picker_inputs_len: self.path_picker_inputs.len(),
            managed_path_pickers_len: self.managed_path_pickers.len(),
            active_settings_expanders_len: self.active_settings_expanders.borrow().len(),
            scroll_areas_len: self.scroll_areas.borrow().len(),
            collector_scroll_areas_len: self.collector.scroll_areas.len(),
            collector_primitives_len: self.collector.primitives.len(),
            collector_regions_len: self.collector.regions.len(),
            collector_backdrops_len: self.collector.backdrops.len(),
            extra_atlas_uploads_len: self.extra_atlas_uploads.len(),
            ephemeral_nodes_len: self.ephemeral_nodes.len(),
        }
    }

    pub fn with_error_boundary<F, G>(&mut self, key: u64, build: F, fallback: G) -> bool
    where
        F: FnOnce(&mut Self),
        G: FnOnce(&str, &mut Self),
    {
        let saved_parent = self.parent;
        let saved_depth = self.depth;
        let saved_z_base = self.z_base;
        let saved_key_scope = self.key_scope;
        let saved_in_tooltip = self.in_tooltip_overlay;
        let saved_overlay_cta_scope = self.overlay_primary_cta_scope;
        let saved_in_settings_trailing_slot = self.in_settings_trailing_slot;
        let saved_pending_len = self.pending.len();
        let saved_ephemeral_len = self.ephemeral_nodes.len();
        let saved_parent_children_len = self
            .declared_children
            .get(&saved_parent)
            .map_or(0, Vec::len);
        let saved_overlay_ranges_len = self.overlay_pending_ranges.len();
        let saved_workspace_ranges_len = self.workspace_pending_ranges.len();
        let saved_semantic_regions_len = self.semantic_regions.len();
        let saved_memo_state = self.memo_cache.capture_unwind_state();
        let saved_widget_touch_state = self.widget_state.borrow().touch_capture_state();

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            build(self);
        }));

        match result {
            Ok(()) => true,
            Err(payload) => {
                let summary = extract_view_panic_summary(payload.as_ref());
                self.parent = saved_parent;
                self.depth = saved_depth;
                self.z_base = saved_z_base;
                self.key_scope = saved_key_scope;
                self.in_tooltip_overlay = saved_in_tooltip;
                self.overlay_primary_cta_scope = saved_overlay_cta_scope;
                self.in_settings_trailing_slot = saved_in_settings_trailing_slot;
                self.pending.truncate(saved_pending_len);
                self.ephemeral_nodes.truncate(saved_ephemeral_len);
                self.overlay_pending_ranges
                    .truncate(saved_overlay_ranges_len);
                self.workspace_pending_ranges
                    .truncate(saved_workspace_ranges_len);
                self.semantic_regions.truncate(saved_semantic_regions_len);
                self.memo_cache.restore_unwind_state(saved_memo_state);
                self.widget_state
                    .borrow_mut()
                    .restore_touch_capture_state(saved_widget_touch_state);

                let rolled_back_children: Vec<NodeId> =
                    if let Some(children) = self.declared_children.get_mut(&saved_parent) {
                        if children.len() > saved_parent_children_len {
                            children.drain(saved_parent_children_len..).collect()
                        } else {
                            Vec::new()
                        }
                    } else {
                        Vec::new()
                    };
                let mut prune_stack = rolled_back_children.clone();
                while let Some(node_id) = prune_stack.pop() {
                    if let Some(sub_children) = self.declared_children.remove(&node_id) {
                        prune_stack.extend(sub_children);
                    }
                    if let Some(node_data) = self.world.get(node_id) {
                        let node_key = node_data.desc.key;
                        if node_key != 0 {
                            self.seen_keys.remove(&node_key);
                            if self.node_keys.get(&node_key) == Some(&node_id) {
                                self.node_keys.remove(&node_key);
                            }
                        }
                    }
                }
                for child in rolled_back_children {
                    if self.world.get(child).is_some() {
                        self.world.remove(child);
                    }
                }

                let boundary_key = self.scoped_key(key);
                crate::crash::record_breadcrumb(
                    self.atlas_clock,
                    "view_error_boundary",
                    format!("boundary_key={boundary_key:#x} panic_caught=true"),
                );
                let _ = crate::crash::report_runtime_fault(
                    crate::crash::RuntimeFaultKind::ViewPanic { boundary_key },
                    summary.clone(),
                    format!("view error boundary caught panic (key={boundary_key:#x})"),
                );

                fallback(&summary, self);
                false
            }
        }
    }

    pub fn opacity(&mut self, key: u64, opacity: f32, build: impl FnOnce(&mut Self)) -> NodeId {
        let clamped = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.container_with_opacity(key, RawNodeDesc::container(), clamped, build)
    }

    #[track_caller]
    pub fn container_with_opacity(
        &mut self,
        key: u64,
        mut desc: RawNodeDesc,
        opacity: f32,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let clamped = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        desc.opacity = 1.0;
        let z_base = self.z_base;
        let anchor_node = self.parent;
        self.pending.push(PendingWidget {
            key: 0,
            node: anchor_node,
            spec: WidgetSpec::OpacityScopeBegin { opacity: clamped },
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
        let node = self.container(key, desc, build);
        self.pending.push(PendingWidget {
            key: 0,
            node,
            spec: WidgetSpec::OpacityScopeEnd,
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
        node
    }

    #[inline]
    #[must_use]
    pub const fn in_opaque_surface_scope(&self) -> bool {
        self.opaque_surface_depth > 0 || self.collector.in_opaque_surface_scope()
    }

    pub fn with_opaque_surface<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        struct OpaqueSurfaceGuard<'v, 'a> {
            view: &'v mut ViewBuilder<'a>,
            prev_depth: u32,
            anchor_node: NodeId,
            z_base: u16,
            depth_z: u16,
        }

        impl Drop for OpaqueSurfaceGuard<'_, '_> {
            fn drop(&mut self) {
                self.view.opaque_surface_depth = self.prev_depth;
                self.view.collector.pop_opaque_surface();
                self.view.pending.push(PendingWidget {
                    key: 0,
                    node: self.anchor_node,
                    spec: WidgetSpec::OpaqueSurfaceScopeEnd,
                    z_base: self.z_base,
                    depth_z: self.depth_z,
                });
            }
        }

        let z_base = self.z_base;
        let depth_z = container_depth_z_offset(z_base, self.depth.saturating_sub(1));
        let anchor_node = self.parent;
        let prev_depth = self.opaque_surface_depth;
        self.pending.push(PendingWidget {
            key: 0,
            node: anchor_node,
            spec: WidgetSpec::OpaqueSurfaceScopeBegin,
            z_base,
            depth_z,
        });
        self.collector.push_opaque_surface();
        self.opaque_surface_depth = prev_depth.saturating_add(1);
        let guard = OpaqueSurfaceGuard {
            view: self,
            prev_depth,
            anchor_node,
            z_base,
            depth_z,
        };
        f(guard.view)
    }

    pub(crate) fn popup_slide_scope<R>(
        &mut self,
        panel_key: u64,
        panel_rect: Rect,
        edge: unbound_anim::SlideEdge,
        build: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let host_node = self.parent;
        let z_base = self.z_base;
        self.pending.push(PendingWidget {
            key: mix_key(
                panel_key,
                crate::overlay_motion::POPUP_SLIDE_SCOPE_BEGIN_SALT,
            ),
            node: host_node,
            spec: WidgetSpec::PopupSlideScopeBegin {
                panel_key,
                panel_rect,
                edge,
            },
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
        let result = build(self);
        self.pending.push(PendingWidget {
            key: mix_key(panel_key, crate::overlay_motion::POPUP_SLIDE_SCOPE_END_SALT),
            node: host_node,
            spec: WidgetSpec::PopupSlideScopeEnd,
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
        result
    }

    #[track_caller]
    pub fn list<T>(
        &mut self,
        scope_id: u64,
        items: &[T],
        transition: LayoutTransitionConfig,
        item_key: impl Fn(&T) -> u64,
        render_item: impl FnMut(&mut Self, &T),
    ) -> NodeId {
        self.list_with_config(
            scope_id,
            items,
            ListConfig::default(),
            transition,
            item_key,
            render_item,
        )
    }

    #[track_caller]
    pub fn list_with_config<T>(
        &mut self,
        scope_id: u64,
        items: &[T],
        list_config: ListConfig,
        transition: LayoutTransitionConfig,
        item_key: impl Fn(&T) -> u64,
        mut render_item: impl FnMut(&mut Self, &T),
    ) -> NodeId {
        let scope_desc = list_config.resolve_container_desc();
        let item_desc = list_config.resolve_item_desc();
        let effective_transition = match list_config.layout {
            ListLayout::Horizontal { .. } => transition.with_axis(LayoutTransitionAxis::Horizontal),
            ListLayout::Vertical { .. } | ListLayout::Flow { .. } => transition,
        };
        let node = self.layout_transition_scope_with_desc(
            scope_id,
            scope_desc,
            effective_transition,
            |list_ui| {
                for item in items {
                    let biz_key = item_key(item);
                    let node_key = mix_key(scope_id, biz_key);
                    list_ui.layout_transition_item_with_node_key(
                        node_key,
                        biz_key,
                        item_desc,
                        unbound_anim::LayoutEnterHint::Auto,
                        |item_ui| render_item(item_ui, item),
                    );
                }
            },
        );
        self.world
            .set_debug_meta_if_absent(node, NodeDebugMeta::new("List").with_role_name("List"));
        self.declare_semantic(scope_id, Role::List, "List");
        node
    }

    pub fn cross_fade_layers<K: Clone + PartialEq>(
        &mut self,
        base_key: u64,
        state: &LayerCrossFadeState<K>,
        mut render_layer: impl FnMut(&mut Self, &CrossFadeLayer<K>),
    ) {
        for (idx, layer) in state.layers().iter().enumerate() {
            let layer_key = base_key
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .wrapping_add(u64::from(layer.z_order))
                .wrapping_add(idx as u64 + 1);
            self.opacity(layer_key, layer.opacity, |ui| {
                render_layer(ui, layer);
            });
        }
    }

    #[track_caller]
    pub fn widget(&mut self, key: u64, mut desc: RawNodeDesc, spec: WidgetSpec) -> NodeId {
        desc.key = key;
        let explicit_rect_size = |rect: Rect| {
            (rect.width() > 0.0 && rect.height() > 0.0)
                .then_some(Vec2::new(rect.width(), rect.height()))
        };
        let intrinsic = match &spec {
            WidgetSpec::UiWidget(widget) => {
                let any = widget.as_any();
                if let Some(btn) = any.downcast_ref::<unbound_widgets::ButtonDesc>() {
                    explicit_rect_size(btn.rect)
                } else if let Some(cb) = any.downcast_ref::<unbound_widgets::CheckboxDesc>() {
                    explicit_rect_size(cb.rect)
                } else if let Some(sw) = any.downcast_ref::<unbound_widgets::SwitchDesc>() {
                    explicit_rect_size(sw.rect)
                } else if let Some(rd) = any.downcast_ref::<unbound_widgets::RadioDesc>() {
                    explicit_rect_size(rd.rect)
                } else if let Some(lk) = any.downcast_ref::<unbound_widgets::HyperlinkButtonDesc>()
                {
                    explicit_rect_size(lk.rect)
                } else {
                    None
                }
            }
            WidgetSpec::Progress { desc: pr, .. } => explicit_rect_size(pr.rect),
            WidgetSpec::Badge(badge) => explicit_rect_size(badge.rect),
            WidgetSpec::Divider(div) => explicit_rect_size(div.rect),
            WidgetSpec::Image(img) => (img.rect.width() > 0.0 || img.rect.height() > 0.0)
                .then_some(Vec2::new(img.rect.width(), img.rect.height())),
            WidgetSpec::ProceduralGrid(grid) => (grid.rect.width() > 0.0
                || grid.rect.height() > 0.0)
                .then_some(Vec2::new(grid.rect.width(), grid.rect.height())),
            WidgetSpec::GradientSurface(grad) => (grad.rect.width() > 0.0
                || grad.rect.height() > 0.0)
                .then_some(Vec2::new(grad.rect.width(), grad.rect.height())),
            WidgetSpec::Checkerboard(cb) => (cb.rect.width() > 0.0 || cb.rect.height() > 0.0)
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
            WidgetSpec::CanvasDrawList { bounds_hint, .. } => {
                bounds_hint.filter(|s| s.x.is_finite() && s.y.is_finite() && s.x > 0.0 && s.y > 0.0)
            }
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
                let desc = &spec.desc;
                (desc.rect.width() > 0.0).then_some(Vec2::new(
                    desc.rect.width(),
                    if desc.rect.height() > 0.0 {
                        desc.rect.height()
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
            | WidgetSpec::TextInline { .. }
            | WidgetSpec::TitleBarSlotShield
            | WidgetSpec::RichTextLine(_)
            | WidgetSpec::BoxSurface { .. }
            | WidgetSpec::BoxOutline { .. }
            | WidgetSpec::InteractiveHit { .. }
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
            if desc.width.kind() == DimUnit::Auto {
                desc.width = Dim::px(size.x);
            }
            if desc.height.kind() == DimUnit::Auto {
                desc.height = Dim::px(size.y);
            }
        }
        let font_scale = self.ctx.font_scale();
        let mut measure_fp = match &spec {
            WidgetSpec::Text { style, .. } => {
                Some(compute_text_measure_fingerprint(style, true, font_scale))
            }
            WidgetSpec::TextInline { style, .. } => {
                Some(compute_text_measure_fingerprint(style, false, font_scale))
            }
            WidgetSpec::RichTextLine(rich) => {
                Some(compute_rich_text_line_measure_fingerprint(rich, font_scale))
            }
            _ => None,
        };
        let spec = match spec {
            WidgetSpec::UiWidget(widget) => {
                let (scaled, zoomed) = scale_erased_ui_widget_for_font_scale(widget, font_scale);
                if let Some(effective_zoom) = zoomed {
                    measure_fp = Some(compute_zoom_measure_fingerprint(effective_zoom));
                }
                WidgetSpec::UiWidget(scaled)
            }
            other => other,
        };
        let (effective_key, node) = self.reconcile_node(key, desc, core::panic::Location::caller());
        if let Some(size) = intrinsic {
            if let Some(data) = self.world.get_mut(node) {
                data.measure = Some(size);
            }
        }
        if let Some(fp) = measure_fp {
            self.world.set_measure_fingerprint(node, fp);
        }
        let outline_z_base = self.resolved_node_z_base(&desc);
        self.pending.push(PendingWidget {
            key: effective_key,
            node,
            spec,
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        self.emit_node_outline_if_visible(effective_key, node, &desc, outline_z_base);
        node
    }

    pub(crate) fn resolved_node_z_base(&self, desc: &RawNodeDesc) -> u16 {
        if desc.z_index >= PORTAL_Z_BASE {
            u16::try_from(desc.z_index)
                .unwrap_or(u16::MAX)
                .max(self.z_base)
        } else {
            self.z_base
        }
    }

    pub(crate) fn emit_node_outline_if_visible(
        &mut self,
        effective_key: u64,
        node: NodeId,
        desc: &RawNodeDesc,
        z_base: u16,
    ) {
        let outline_color = desc.resolved_outline_color();
        if desc.outline_width <= 0.0 || !outline_color.is_visible() {
            return;
        }
        let outline_local_z = if z_base >= PORTAL_Z_BASE as u16 {
            let base = container_depth_z_offset(z_base, self.depth);
            let elevated = u16::from(
                desc.resolved_outline_z_offset()
                    >= unbound_abi::OUTLINE_Z_ELEVATED.as_u16_clamped(),
            );
            base.saturating_add(elevated)
        } else {
            desc.resolved_outline_z_offset()
        };
        self.pending.push(PendingWidget {
            key: effective_key
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .wrapping_add(2),
            node,
            spec: WidgetSpec::BoxOutline {
                color: outline_color,
                width: desc.outline_width,
                offset: desc.outline_offset,
                radii: desc.radius,
                opacity: desc.opacity,
                local_z_offset: outline_local_z,
            },
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth),
        });
    }

    pub(crate) fn with_settings_trailing_slot<R>(
        &mut self,
        active: bool,
        build: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let prev = self.in_settings_trailing_slot;
        self.in_settings_trailing_slot = active;
        let out = build(self);
        self.in_settings_trailing_slot = prev;
        out
    }

    #[track_caller]
    pub fn slider_fill(&mut self, key: u64, desc: SliderDesc) -> NodeId {
        let mut layout = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .flags(NodeFlags::CLIP);
        layout.min_width = Dim::px(0.0);
        layout.flex_shrink = 1.0;
        self.add_with_layout(key, layout, desc)
    }

    #[track_caller]
    pub fn slider_sized(&mut self, key: u64, desc: SliderDesc, width_px: f32) -> NodeId {
        let clamped_w = if width_px.is_finite() {
            width_px.max(0.0)
        } else {
            0.0
        };
        let mut layout = RawNodeDesc::container()
            .width(Dim::px(clamped_w))
            .flags(NodeFlags::CLIP);
        layout.min_width = Dim::px(0.0);
        layout.flex_shrink = 1.0;
        self.add_with_layout(key, layout, desc)
    }

    #[track_caller]
    pub fn text_input(&mut self, key: u64, desc: unbound_widgets::TextInputDesc) -> NodeId {
        let node = self.add(key, desc);
        self.world.set_debug_meta_if_absent(
            node,
            NodeDebugMeta::new("TextInput").with_role_name("TextInput"),
        );
        node
    }

    #[track_caller]
    pub fn text_input_fill(&mut self, key: u64, desc: unbound_widgets::TextInputDesc) -> NodeId {
        let mut layout = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .flags(NodeFlags::CLIP);
        layout.min_width = Dim::px(0.0);
        layout.flex_shrink = 1.0;
        let node = self.add_with_layout(key, layout, desc);
        self.world.set_debug_meta_if_absent(
            node,
            NodeDebugMeta::new("TextInput").with_role_name("TextInput"),
        );
        node
    }

    #[track_caller]
    pub fn text_input_sized(
        &mut self,
        key: u64,
        desc: unbound_widgets::TextInputDesc,
        width_px: f32,
    ) -> NodeId {
        let clamped_w = if width_px.is_finite() {
            width_px.max(0.0)
        } else {
            0.0
        };
        let mut layout = RawNodeDesc::container()
            .width(Dim::px(clamped_w))
            .flags(NodeFlags::CLIP);
        layout.min_width = Dim::px(0.0);
        layout.flex_shrink = 1.0;
        let node = self.add_with_layout(key, layout, desc);
        self.world.set_debug_meta_if_absent(
            node,
            NodeDebugMeta::new("TextInput").with_role_name("TextInput"),
        );
        node
    }

    #[track_caller]
    #[expect(clippy::too_many_arguments)]
    pub fn number_stepper<A: Clone + Send + Sync + 'static>(
        &mut self,
        container_key: u64,
        dec_key: u64,
        input_key: u64,
        inc_key: u64,
        input_desc: unbound_widgets::TextInputDesc,
        input_width_px: f32,
        on_dec: A,
        on_inc: A,
        unit: Option<&str>,
    ) -> NodeId {
        let mut row_desc = RawNodeDesc::container()
            .row()
            .align(unbound_abi::Align::Center)
            .gap(6.0);
        row_desc.min_width = Dim::px(0.0);
        row_desc.flex_shrink = 1.0;
        self.container(container_key, row_desc, |stepper| {
            stepper.with_settings_trailing_slot(false, |stepper| {
                stepper.button_action(
                    dec_key,
                    ButtonDesc::label("-")
                        .variant(unbound_widgets::ButtonVariant::Secondary)
                        .size(unbound_widgets::ButtonSize::Sm),
                    on_dec,
                );
                stepper.text_input_sized(input_key, input_desc, input_width_px);
                stepper.button_action(
                    inc_key,
                    ButtonDesc::label("+")
                        .variant(unbound_widgets::ButtonVariant::Secondary)
                        .size(unbound_widgets::ButtonSize::Sm),
                    on_inc,
                );
                if let Some(u) = unit
                    && !u.is_empty()
                {
                    stepper.text_muted(
                        mix_key(input_key, 0x4e75_0002),
                        u,
                        unbound_theme::typography::font_size::CAPTION,
                    );
                }
            });
        })
    }

    #[track_caller]
    pub fn search_box(&mut self, key: u64, desc: unbound_widgets::SearchBoxDesc) -> NodeId {
        let node = self.add(key, desc);
        self.world.set_debug_meta_if_absent(
            node,
            NodeDebugMeta::new("SearchBox").with_role_name("SearchBox"),
        );
        node
    }

    #[track_caller]
    pub fn read_only_input(
        &mut self,
        key: u64,
        desc: unbound_widgets::ReadOnlyInputDesc,
    ) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn selectable_text(
        &mut self,
        key: u64,
        desc: unbound_widgets::SelectableTextDesc,
    ) -> NodeId {
        self.add(key, desc)
    }

    pub fn text_input_bound<S: 'static>(
        &mut self,
        key: u64,
        desc: unbound_widgets::TextInputDesc,
        setter: impl FnMut(&mut S, &str) + 'static,
    ) -> NodeId {
        let node = self.text_input(key, desc);
        let effective_key = self.world.get(node).map_or(key, |n| n.desc.key);
        self.form_bindings.insert_text::<S>(effective_key, setter);
        node
    }

    #[inline]
    fn resolve_path_picker_root(&self, key: u64) -> u64 {
        if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        }
    }

    #[track_caller]
    pub fn path_picker(&mut self, key: u64, mut desc: unbound_widgets::PathPickerDesc) -> NodeId {
        let effective_root = self.resolve_path_picker_root(key);
        let input_key = unbound_widgets::PathPickerDesc::input_key(effective_root);
        let browse_key = unbound_widgets::PathPickerDesc::browse_key(effective_root);
        let helper_key = unbound_widgets::PathPickerDesc::helper_key(effective_root);
        let row_key = mix_key(effective_root, 1);

        if !desc.has_custom_labels() {
            desc = desc.with_labels(unbound_widgets::PathPickerLabels::for_locale(
                self.ctx.locale,
            ));
        }

        self.registered_path_pickers.push(effective_root);
        self.registered_path_pickers_meta
            .push(crate::path_picker_drop::RegisteredPathPickerMeta {
                root_key: effective_root,
                input_key,
                mode: desc.mode,
                accept_extensions: desc.accept_extensions.clone(),
                accepts_external_drop: desc.accepts_external_drop(),
                z: desc.z.max(self.z_base),
                labels: desc.labels.clone(),
            });
        self.path_picker_inputs.insert(input_key, effective_root);
        if let Some(binding) = self.managed_path_pickers.get(&browse_key) {
            if binding.fs_completion
                && let Some((_, _, suggestions)) = self.path_completion_cache.get(&effective_root)
            {
                desc.completion_suggestions = suggestions.clone();
            }
            if desc.history_paths.is_empty()
                && let Some(persist_key) = binding.history_persist_key.as_ref()
                && let Some(persisted) = self.path_picker_persisted_history.get(persist_key)
            {
                desc.history_paths = persisted.clone();
            }
        }
        self.path_picker_descs.insert(effective_root, desc.clone());

        let stored_text = self
            .widget_state
            .borrow()
            .get::<unbound_widgets::TextEditState>(input_key)
            .map(|st| st.text().to_owned());
        let effective_text = if self.ctx.focused == Some(input_key) {
            stored_text.unwrap_or_else(|| desc.value.clone())
        } else if !desc.value.is_empty() {
            desc.value.clone()
        } else {
            stored_text.unwrap_or_default()
        };

        let prev_rect_width = self.widget_rect(effective_root).map_or(0.0, |r| r.width());
        let compact = {
            let mut store = self.widget_state.borrow_mut();
            let runtime_state = store
                .use_state::<crate::path_picker_dialog::PathPickerRuntimeState>(effective_root);
            if runtime_state.last_committed.is_none() {
                runtime_state.last_committed =
                    Some(unbound_widgets::normalize_path_input(&effective_text));
            }
            if runtime_state.layout_initialized {
                runtime_state.compact
            } else if prev_rect_width > 0.0 {
                let resolved = unbound_widgets::resolve_path_picker_compact(prev_rect_width, false);
                runtime_state.compact = resolved;
                runtime_state.layout_initialized = true;
                resolved
            } else {
                false
            }
        };

        let drop_visual_state = desc.resolve_drop_visual_state(
            self.global_drag_state,
            self.global_drag_state.hovered_target() == Some(effective_root),
            self.blocked_path_picker_roots.contains(&effective_root),
        );
        let is_standby_hint =
            drop_visual_state == unbound_widgets::PathPickerDropVisualState::Standby;
        let is_drop_morphed = matches!(
            drop_visual_state,
            unbound_widgets::PathPickerDropVisualState::HoverAccept
                | unbound_widgets::PathPickerDropVisualState::HoverReject(_)
        );
        let drop_zone_key = unbound_widgets::PathPickerDesc::drop_zone_key(effective_root);
        let drop_hint_key = unbound_widgets::PathPickerDesc::drop_hint_key(effective_root);

        let (validation, message) = desc.effective_validation(&effective_text);
        let input_desc = desc.text_input_desc(&effective_text);
        let browse_desc = desc.browse_button_desc_for_compact(compact);
        let standby_outline_desc = is_standby_hint.then(|| desc.standby_outline_desc());
        let drop_zone_desc = is_drop_morphed.then(|| {
            let mut dz = desc.drop_zone_desc(drop_visual_state);
            if dz.description.is_none()
                && let Some(helper) = desc.helper_text.as_deref().map(str::trim)
                && !helper.is_empty()
            {
                dz.description = Some(helper.to_owned());
            }
            dz
        });
        let row_gap = desc.gap;
        let browse_width = desc.browse_button_width;
        let browse_tooltip = desc.effective_browse_tooltip().to_owned();
        let show_helper_slot = desc.helper_text.is_some() || desc.reserve_helper_height;
        let input_height = unbound_theme::typography::geometry::INPUT_HEIGHT;
        let total_outer_height = if show_helper_slot {
            input_height + 4.0 + 16.0
        } else {
            input_height
        };

        self.unscoped(|ui| {
            let col_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .gap(if show_helper_slot && !is_drop_morphed {
                    4.0
                } else {
                    0.0
                });
            let root_node = ui.container(effective_root, col_desc, |col| {
                let row_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .align(unbound_abi::Align::Center)
                    .gap(if is_drop_morphed { 0.0 } else { row_gap });
                col.container(row_key, row_desc, |row| {
                    if let Some(dz_desc) = drop_zone_desc {
                        let mut dz_layout = RawNodeDesc::container()
                            .height(Dim::px(total_outer_height))
                            .flex_grow(1.0);
                        dz_layout.min_width = Dim::px(0.0);
                        row.add_with_layout(drop_zone_key, dz_layout, dz_desc);
                    } else {
                        let mut input_layout = RawNodeDesc::container()
                            .height(Dim::px(input_height))
                            .flex_grow(1.0);
                        input_layout.min_width = Dim::px(0.0);
                        row.add_with_layout(input_key, input_layout, input_desc);

                        let mut btn_layout = if compact {
                            RawNodeDesc::container()
                                .width(Dim::px(browse_width))
                                .height(Dim::px(input_height))
                        } else {
                            RawNodeDesc::container().height(Dim::px(input_height))
                        };
                        btn_layout.flex_shrink = 0.0;
                        row.add_with_layout(browse_key, btn_layout, browse_desc);

                        if let Some(outline_desc) = standby_outline_desc {
                            let hint_layout = RawNodeDesc::container()
                                .absolute()
                                .width(Dim::percent(100.0))
                                .height(Dim::percent(100.0))
                                .flags(NodeFlags::POINTER_THROUGH);
                            row.add_with_layout(drop_hint_key, hint_layout, outline_desc);
                        }
                    }
                });

                if show_helper_slot && !is_drop_morphed {
                    let helper_slot = RawNodeDesc::container()
                        .row()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(16.0))
                        .align(unbound_abi::Align::Center);
                    col.container(mix_key(effective_root, 2), helper_slot, |slot| {
                        if let Some(msg) = message.as_ref() {
                            let tone = match validation {
                                unbound_widgets::text_input::ValidationState::Error => {
                                    unbound_theme::Token::ERROR
                                }
                                unbound_widgets::text_input::ValidationState::Warning => {
                                    unbound_theme::Token::WARNING
                                }
                                unbound_widgets::text_input::ValidationState::None => {
                                    unbound_theme::Token::TEXT_SECONDARY
                                }
                            };
                            slot.text_inline(helper_key, msg.clone(), TextStyle::sized(12.0), tone);
                        }
                    });
                }
            });

            if !is_drop_morphed {
                if compact && !browse_tooltip.is_empty() {
                    let _ = ui.tooltip_for(
                        browse_key,
                        unbound_widgets::TooltipDesc::labeled(
                            Rect::ZERO,
                            Rect::ZERO,
                            browse_tooltip,
                        ),
                    );
                }

                let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(effective_root);
                let dropdown_render_data =
                    if !desc.disabled && !ui.blocked_path_picker_roots.contains(&effective_root) {
                        let mut store = ui.widget_state.borrow_mut();
                        if let Some(comp) = store
                            .get_mut::<unbound_widgets::PathPickerCompletionState>(dropdown_key)
                        {
                            comp.sync_history_from_desc(&desc);
                            if comp.dropdown_open {
                                let (mode, items) = comp.dropdown_items(&desc);
                                let footer = comp.dropdown_footer(&desc);
                                if let Some(active_mode) = mode
                                    && (!items.is_empty() || footer.is_some())
                                {
                                    let highlight_query = if active_mode
                                        == unbound_widgets::PathPickerDropdownMode::Completion
                                        && !effective_text.trim().is_empty()
                                    {
                                        Some(effective_text.clone())
                                    } else {
                                        None
                                    };
                                    Some((
                                        items,
                                        footer,
                                        comp.search.highlighted_index,
                                        comp.hovered_index,
                                        highlight_query,
                                    ))
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                let dropdown_open = dropdown_render_data.is_some();

                if let Some((items, footer, selected_index, hovered_index, highlight_query)) =
                    dropdown_render_data
                    && let Some(anchor_rect) = ui.widget_rect(input_key)
                    && anchor_rect.width() > 0.0
                    && anchor_rect.height() > 0.0
                {
                    let viewport = ui.viewport_rect();
                    let mut dd_desc = desc.dropdown_desc(
                        anchor_rect,
                        viewport,
                        items,
                        selected_index,
                        hovered_index,
                        highlight_query,
                        8,
                    );
                    if let Some(footer) = footer {
                        dd_desc = dd_desc.with_footer(footer);
                    }
                    let dd_layout_metrics =
                        unbound_widgets::compute_input_dropdown_layout(&dd_desc);
                    let bounds = dd_layout_metrics.popup_rect;
                    let layer_key =
                        unbound_widgets::PathPickerDesc::dropdown_overlay_key(effective_root);
                    let entry = unbound_widgets::overlay::OverlayEntry::popover(
                        layer_key,
                        unbound_widgets::overlay::OverlayAnchor::Mounted(
                            unbound_widgets::overlay::MountedKey::from_raw(input_key),
                        ),
                        bounds,
                    );
                    let dd_widget_key = mix_key(dropdown_key, 0x5649_4557);
                    let dd_widget = crate::path_picker_dialog::PathPickerDropdownWidget::new(
                        dropdown_key,
                        dd_desc,
                    );
                    let _ = ui.overlay_layer(layer_key, entry, |ov| {
                        let dd_layout = RawNodeDesc::container().absolute().bounds(
                            0.0,
                            0.0,
                            bounds.width().max(1.0),
                            bounds.height().max(1.0),
                        );
                        ov.add_with_layout(dd_widget_key, dd_layout, dd_widget);
                    });
                }

                if !show_helper_slot
                    && !desc.disabled
                    && validation != unbound_widgets::text_input::ValidationState::None
                    && let Some(err_msg) = message
                {
                    ui.memo_cache.record_managed_tooltip_anchor(input_key, 0);
                    ui.managed_tooltip_anchors.insert(input_key, 0);
                    let show_validation_bubble =
                        !ui.blocked_path_picker_roots.contains(&effective_root)
                            && !dropdown_open
                            && (desc.should_show_validation_tooltip(
                                &effective_text,
                                ui.ctx.focused == Some(input_key),
                                dropdown_open,
                            ) || ui.ctx.hovered == Some(input_key)
                                || ui.active_managed_tooltip_anchor == Some(input_key));
                    if show_validation_bubble
                        && let Some(anchor_rect) = ui.widget_rect(input_key)
                        && anchor_rect.width() > 0.0
                        && anchor_rect.height() > 0.0
                    {
                        let viewport = ui.viewport_rect();
                        let mut tip_desc =
                            unbound_widgets::TooltipDesc::labeled(anchor_rect, viewport, err_msg)
                                .with_placement(unbound_widgets::overlay::Placement::BottomStart);
                        {
                            let mut text_ctx = unbound_widgets::TextCtx {
                                engine: ui.text_engine,
                                cache: ui.glyph_cache,
                                atlas_clock: ui.atlas_clock,
                                raster_scale: ui.ctx.effective_scale,
                                caret_blink_visible: true,
                            };
                            tip_desc = tip_desc.measured_with_text_ctx(&mut text_ctx);
                        }
                        let tip_key =
                            unbound_widgets::PathPickerDesc::validation_tooltip_key(effective_root);
                        let layer_key = mix_key(tip_key, 0x4C41_5952);
                        let bounds = tip_desc.rect();
                        let entry = unbound_widgets::overlay::OverlayEntry::tooltip(
                            layer_key, input_key, bounds,
                        );
                        let _ = ui.overlay_layer(layer_key, entry, |ov| {
                            let tip_layout = RawNodeDesc::container()
                                .absolute()
                                .bounds(0.0, 0.0, bounds.width().max(1.0), bounds.height().max(1.0))
                                .flags(NodeFlags::POINTER_THROUGH);
                            ov.add_with_layout(tip_key, tip_layout, tip_desc);
                        });
                    }
                }
            }

            root_node
        })
    }

    #[track_caller]
    pub fn path_picker_bound<S: 'static>(
        &mut self,
        key: u64,
        desc: unbound_widgets::PathPickerDesc,
        on_change: impl FnMut(&mut S, &str) + 'static,
    ) -> NodeId {
        let effective_root = self.resolve_path_picker_root(key);
        let input_key = unbound_widgets::PathPickerDesc::input_key(effective_root);
        self.form_bindings.insert_text::<S>(input_key, on_change);
        self.path_picker(key, desc)
    }

    #[track_caller]
    pub fn path_picker_bound_with_commit<S: 'static>(
        &mut self,
        key: u64,
        desc: unbound_widgets::PathPickerDesc,
        on_change: impl FnMut(&mut S, &str) + 'static,
        on_commit: impl FnMut(&mut S, &str) + 'static,
    ) -> NodeId {
        let effective_root = self.resolve_path_picker_root(key);
        let input_key = unbound_widgets::PathPickerDesc::input_key(effective_root);
        self.form_bindings.insert_text::<S>(input_key, on_change);
        self.form_bindings
            .insert_text_commit::<S>(input_key, on_commit);
        self.path_picker(key, desc)
    }

    #[track_caller]
    pub fn path_picker_action<S: 'static, A: Clone + Send + Sync + 'static>(
        &mut self,
        key: u64,
        desc: unbound_widgets::PathPickerDesc,
        on_change: impl FnMut(&mut S, &str) + 'static,
        browse_action: A,
    ) -> NodeId {
        let effective_root = self.resolve_path_picker_root(key);
        let input_key = unbound_widgets::PathPickerDesc::input_key(effective_root);
        let browse_key = unbound_widgets::PathPickerDesc::browse_key(effective_root);
        self.form_bindings.insert_text::<S>(input_key, on_change);
        self.unscoped(|ui| {
            ui.bind_action(browse_key, browse_action);
        });
        self.path_picker(key, desc)
    }

    #[track_caller]
    pub fn path_picker_managed<S: 'static>(
        &mut self,
        key: u64,
        desc: unbound_widgets::PathPickerDesc,
        options: crate::path_picker_dialog::PathPickerDialogOptions,
        on_change: impl FnMut(&mut S, &str) + 'static,
    ) -> NodeId {
        let effective_root = self.resolve_path_picker_root(key);
        let input_key = unbound_widgets::PathPickerDesc::input_key(effective_root);
        let browse_key = unbound_widgets::PathPickerDesc::browse_key(effective_root);
        let mode = desc.mode;
        let disabled = desc.disabled;
        let accept_extensions = desc.accept_extensions.clone();
        let fs_completion = options.fs_completion;
        let history_persist_key = options.history_persist_key.clone();
        self.form_bindings.insert_text::<S>(input_key, on_change);
        self.managed_path_pickers.insert(
            browse_key,
            crate::path_picker_dialog::ManagedPathPickerBinding {
                root_key: effective_root,
                input_key,
                mode,
                accept_extensions,
                options,
                fs_completion,
                history_persist_key,
                disabled,
            },
        );
        self.path_picker(key, desc)
    }

    #[track_caller]
    pub fn path_picker_managed_with_commit<S: 'static>(
        &mut self,
        key: u64,
        desc: unbound_widgets::PathPickerDesc,
        options: crate::path_picker_dialog::PathPickerDialogOptions,
        on_change: impl FnMut(&mut S, &str) + 'static,
        on_commit: impl FnMut(&mut S, &str) + 'static,
    ) -> NodeId {
        let effective_root = self.resolve_path_picker_root(key);
        let input_key = unbound_widgets::PathPickerDesc::input_key(effective_root);
        self.form_bindings
            .insert_text_commit::<S>(input_key, on_commit);
        self.path_picker_managed(key, desc, options, on_change)
    }

    #[track_caller]
    pub fn file_drop(&mut self, key: u64, desc: unbound_widgets::FileDropDesc) -> NodeId {
        let effective_key = self.scoped_key(key);
        let modal_barrier_z = self.overlays.top_modal_barrier_z(Self::effective_overlay_z);
        let blocked_by_modal = unbound_widgets::layer_contract::is_node_inert_for_barrier(
            unbound_abi::PackedZ(self.z_base),
            modal_barrier_z,
        );
        {
            let mut store = self.widget_state.borrow_mut();
            let state = store.use_state::<unbound_widgets::FileDropState>(effective_key);
            state.sync_global_drag_state(&desc, self.global_drag_state, blocked_by_modal);
        }
        let mut layout = RawNodeDesc::container();
        if desc.rect.width() > 0.0 {
            layout = layout.width(Dim::px(desc.rect.width()));
        } else {
            layout = layout.width(Dim::percent(100.0));
        }
        if desc.rect.height() > 0.0 {
            layout = layout.height(Dim::px(desc.rect.height()));
        } else {
            layout = layout.height(Dim::px(80.0));
        }
        self.add_with_layout(key, layout, desc)
    }

    pub fn slider_bound<S: 'static>(
        &mut self,
        key: u64,
        desc: SliderDesc,
        setter: impl FnMut(&mut S, f32) + 'static,
    ) -> NodeId {
        let node = self.slider(key, desc);
        let effective_key = self.world.get(node).map_or(key, |n| n.desc.key);
        self.form_bindings.insert_slider::<S>(effective_key, setter);
        node
    }

    #[track_caller]
    pub fn slider_action<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SliderDesc,
        action_fn: impl Fn(f32) -> A + 'static,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let clamped_controlled = Self::clamp_slider_controlled_value(&desc);
        let node = self.slider(raw_key, desc);
        let effective_key = self.world.get(node).map_or(raw_key, |n| n.desc.key);
        self.bind_slider_action_inner(effective_key, clamped_controlled, action_fn);
        node
    }

    #[track_caller]
    pub fn slider_action_sized<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SliderDesc,
        width_px: f32,
        action_fn: impl Fn(f32) -> A + 'static,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let clamped_controlled = Self::clamp_slider_controlled_value(&desc);
        let node = self.slider_sized(raw_key, desc, width_px);
        let effective_key = self.world.get(node).map_or(raw_key, |n| n.desc.key);
        self.bind_slider_action_inner(effective_key, clamped_controlled, action_fn);
        node
    }

    #[track_caller]
    pub fn slider_action_with_layout<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        layout: RawNodeDesc,
        desc: SliderDesc,
        action_fn: impl Fn(f32) -> A + 'static,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let clamped_controlled = Self::clamp_slider_controlled_value(&desc);
        let node = self.add_with_layout(raw_key, layout, desc);
        let effective_key = self.world.get(node).map_or(raw_key, |n| n.desc.key);
        self.bind_slider_action_inner(effective_key, clamped_controlled, action_fn);
        node
    }

    fn clamp_slider_controlled_value(desc: &SliderDesc) -> f32 {
        let lo = desc.min.min(desc.max);
        let hi = desc.min.max(desc.max);
        if desc.value.is_finite() {
            desc.value.clamp(lo, hi)
        } else {
            lo
        }
    }

    fn bind_slider_action_inner<A: Clone + Send + Sync + 'static>(
        &mut self,
        effective_key: u64,
        clamped_controlled: f32,
        action_fn: impl Fn(f32) -> A + 'static,
    ) {
        #[derive(Copy, Clone, Debug)]
        struct ControlledSliderValue(f32);

        {
            let mut store = self.widget_state.borrow_mut();
            let prev_controlled = store
                .get::<ControlledSliderValue>(effective_key)
                .map(|c| c.0);
            if let Some(prev) = prev_controlled
                && (clamped_controlled - prev).abs() > 1e-5
            {
                store.insert_state(effective_key, clamped_controlled);
            }
            store.insert_state(effective_key, ControlledSliderValue(clamped_controlled));
            let cur = store
                .get::<f32>(effective_key)
                .copied()
                .unwrap_or(clamped_controlled);
            store.insert_state(effective_key, action_fn(cur));
        }
        self.form_bindings
            .insert_slider_action::<A>(effective_key, action_fn);
    }

    pub fn switch_bound<S: 'static>(
        &mut self,
        key: u64,
        desc: SwitchDesc,
        setter: impl FnMut(&mut S, bool) + 'static,
    ) -> NodeId {
        let node = self.switch(key, desc);
        let effective_key = self.world.get(node).map_or(key, |n| n.desc.key);
        self.form_bindings.insert_switch::<S>(effective_key, setter);
        node
    }

    #[track_caller]
    pub fn select(&mut self, key: u64, desc: unbound_widgets::SelectDesc) -> NodeId {
        self.add(key, desc)
    }

    pub fn select_bound<S: 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        desc: unbound_widgets::SelectDesc,
        setter: impl FnMut(&mut S, usize) + 'static,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let node = self.select(raw_key, desc);
        let effective_key = self.world.get(node).map_or(raw_key, |n| n.desc.key);
        self.form_bindings.insert_select::<S>(effective_key, setter);
        node
    }

    #[track_caller]
    pub fn select_bound_with_layout<S: 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        layout: RawNodeDesc,
        desc: unbound_widgets::SelectDesc,
        setter: impl FnMut(&mut S, usize) + 'static,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let node = self.add_with_layout(raw_key, layout, desc);
        let effective_key = self.world.get(node).map_or(raw_key, |n| n.desc.key);
        self.form_bindings.insert_select::<S>(effective_key, setter);
        node
    }

    pub fn select_action<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        desc: unbound_widgets::SelectDesc,
        action_fn: impl Fn(usize) -> A + 'static,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let option_count = desc.options.len();
        let disabled_flags: Vec<bool> = (0..option_count)
            .map(|idx| desc.option_disabled(idx))
            .collect();
        let node = self.select(raw_key, desc);
        let effective_key = self.world.get(node).map_or(raw_key, |n| n.desc.key);
        self.bind_select_option_actions(effective_key, disabled_flags, action_fn);
        node
    }

    #[track_caller]
    pub fn select_action_with_layout<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        layout: RawNodeDesc,
        desc: unbound_widgets::SelectDesc,
        action_fn: impl Fn(usize) -> A + 'static,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let option_count = desc.options.len();
        let disabled_flags: Vec<bool> = (0..option_count)
            .map(|idx| desc.option_disabled(idx))
            .collect();
        let node = self.add_with_layout(raw_key, layout, desc);
        let effective_key = self.world.get(node).map_or(raw_key, |n| n.desc.key);
        self.bind_select_option_actions(effective_key, disabled_flags, action_fn);
        node
    }

    #[track_caller]
    pub fn segmented(&mut self, key: u64, desc: unbound_widgets::SegmentedDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn segmented_action<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        desc: unbound_widgets::SegmentedDesc,
        action_fn: impl Fn(usize) -> A + 'static,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let slot_count = desc.count();
        let disabled_mask = desc.disabled_mask;
        let node = self.segmented(raw_key, desc);
        let effective_key = self.world.get(node).map_or(raw_key, |n| n.desc.key);
        self.unscoped(|ui| {
            for idx in 0..slot_count {
                let slot_key = unbound_widgets::segmented_slot_node(effective_key, idx);
                let slot_disabled = idx < u64::BITS as usize && ((disabled_mask >> idx) & 1) == 1;
                if slot_disabled {
                    ui.widget_state.borrow_mut().remove_state::<A>(slot_key);
                } else {
                    ui.bind_action(slot_key, action_fn(idx));
                }
            }
        });
        node
    }

    #[track_caller]
    pub fn toggle_split_button(
        &mut self,
        key: impl KeyDiscriminator,
        desc: unbound_widgets::ToggleSplitButtonDesc,
        primary_action: impl Into<String>,
        dropdown_action: impl Into<String>,
    ) -> NodeId {
        self.toggle_split_button_action(key, desc, primary_action.into(), dropdown_action.into())
    }

    #[track_caller]
    pub fn toggle_split_button_action<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: impl KeyDiscriminator,
        desc: unbound_widgets::ToggleSplitButtonDesc,
        primary_action: A,
        dropdown_action: A,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let disabled = desc.disabled;
        let node = self.add(raw_key, desc);
        let effective_key = self.world.get(node).map_or(raw_key, |n| n.desc.key);
        let main_key = unbound_widgets::toggle_split_main_node(effective_key);
        let dropdown_key = unbound_widgets::toggle_split_dropdown_node(effective_key);
        self.unscoped(|ui| {
            if disabled {
                let mut store = ui.widget_state.borrow_mut();
                store.remove_state::<A>(main_key);
                store.remove_state::<A>(dropdown_key);
            } else {
                ui.bind_action(main_key, primary_action);
                ui.bind_action(dropdown_key, dropdown_action);
            }
        });
        node
    }

    #[track_caller]
    pub fn banner(&mut self, key: u64, desc: unbound_widgets::BannerDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn wizard_steps(&mut self, key: u64, desc: unbound_widgets::WizardStepsDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn copy_button(&mut self, key: u64, mut desc: unbound_widgets::CopyButtonDesc) -> NodeId {
        if !desc.has_custom_labels() {
            desc = desc.with_locale(self.ctx.locale);
        }
        self.add(key, desc)
    }

    #[track_caller]
    pub fn toast(&mut self, key: u64, entry: unbound_widgets::ToastEntry) -> NodeId {
        self.add(key, entry)
    }

    #[track_caller]
    pub fn media_progress_bar(&mut self, key: u64, desc: MediaProgressBarDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn media_progress_bar_with_layout(
        &mut self,
        key: u64,
        layout: RawNodeDesc,
        desc: MediaProgressBarDesc,
    ) -> NodeId {
        self.add_with_layout(key, layout, desc)
    }

    #[track_caller]
    pub fn media_transport_controls(
        &mut self,
        key: u64,
        desc: MediaTransportControlsDesc,
    ) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn media_transport_controls_with_layout(
        &mut self,
        key: u64,
        layout: RawNodeDesc,
        desc: MediaTransportControlsDesc,
    ) -> NodeId {
        self.add_with_layout(key, layout, desc)
    }

    #[track_caller]
    pub fn hotkey_input(&mut self, key: u64, desc: unbound_widgets::HotkeyInputDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn color_picker(&mut self, key: u64, desc: unbound_widgets::ColorPickerDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn color_swatch(&mut self, key: u64, desc: unbound_widgets::ColorSwatchDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn code_block(&mut self, key: u64, desc: unbound_widgets::CodeBlockDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn code_editor(&mut self, key: u64, desc: unbound_widgets::CodeEditorDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn number_input(&mut self, key: u64, desc: unbound_widgets::NumberInputDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn combobox(&mut self, key: u64, desc: unbound_widgets::ComboboxDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn autocomplete(&mut self, key: u64, desc: unbound_widgets::AutoCompleteDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn tabs(&mut self, key: u64, desc: unbound_widgets::TabsDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn chart(&mut self, key: u64, desc: unbound_widgets::ChartDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn generic_data_table(
        &mut self,
        key: u64,
        desc: unbound_widgets::GenericDataTableDesc,
    ) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn terminal_view(&mut self, key: u64, desc: unbound_widgets::TerminalViewDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn task_hud(&mut self, key: u64, mut desc: unbound_widgets::TaskHudDesc) -> NodeId {
        if desc.hidden || (desc.tasks.is_empty() && desc.total_task_count == 0) {
            return self.world.root();
        }
        let viewport = self.viewport_rect();
        let floating_rect = desc.resolved_floating_rect(viewport);
        if floating_rect.width() <= 0.0 || floating_rect.height() <= 0.0 {
            return self.world.root();
        }
        let overlay_z = LayerTier::GLOBAL_ISLAND_BASE;
        desc.rect = floating_rect;
        desc.z = overlay_z;

        let container_key = key.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(0x7A5C);
        let entry = unbound_widgets::overlay::OverlayEntry::floating_chrome(0, floating_rect);
        let mut hud_node = self.world.root();
        let overlay_node = self.overlay_layer(container_key, entry, |ui| {
            hud_node = ui.add(key, desc);
        });
        if overlay_node != self.world.root() {
            self.world.set_debug_meta(
                overlay_node,
                NodeDebugMeta::new("TaskHudOverlay").with_role_name("Status"),
            );
        }
        hud_node
    }

    #[track_caller]
    pub fn performance_monitor(
        &mut self,
        key: u64,
        desc: unbound_widgets::PerformanceMonitorDesc,
    ) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn perf_status_bar_item(
        &mut self,
        key: u64,
        mut desc: unbound_widgets::PerfStatusBarItemDesc,
    ) -> NodeId {
        if !desc.has_custom_labels() {
            desc = desc.with_locale(self.ctx.locale);
        }
        if desc.viewport.width() <= 0.0 || desc.viewport.height() <= 0.0 {
            desc.viewport = self.viewport_rect();
        }
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        let phase = if self.ctx.pressed == Some(effective_key) {
            unbound_widgets::PointerPhase::Pressed
        } else if self.ctx.hovered == Some(effective_key) {
            unbound_widgets::PointerPhase::Hovered
        } else {
            unbound_widgets::PointerPhase::Idle
        };
        let control = ControlState {
            phase,
            ..ControlState::default()
        };
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: self.text_engine,
            cache: self.glyph_cache,
            atlas_clock: self.atlas_clock,
            raster_scale: self.ctx.effective_scale,
            caret_blink_visible: true,
        };
        let measured = unbound_widgets::UiWidget::intrinsic_size(&desc, &mut text_ctx);
        let (_, bg_token, border_token, _) = desc.resolved_pill_tokens(control);
        let mut layout = RawNodeDesc::container()
            .width(Dim::px(measured.x))
            .height(Dim::px(measured.y))
            .radius(desc.style.resolved_corner_radius())
            .fill_token(u32::from(bg_token.raw()))
            .flags(NodeFlags::INTERACTIVE | NodeFlags::CLIP);
        if border_token != unbound_theme::Token::NONE {
            layout = layout.outline(border_token.raw(), 1.0);
        }
        layout.flex_shrink = 0.0;
        self.add_with_layout(key, layout, desc)
    }

    #[track_caller]
    pub fn pipeline_view(&mut self, key: u64, desc: unbound_widgets::PipelineViewDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn shell_icon(&mut self, key: u64, desc: unbound_widgets::ShellIconDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn icon_button(&mut self, key: u64, desc: unbound_widgets::IconButtonDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn brand_badge(&mut self, key: u64, desc: unbound_widgets::AppBrandBadgeDesc) -> NodeId {
        self.add(key, desc)
    }

    #[track_caller]
    pub fn feature_card(&mut self, key: u64, desc: unbound_widgets::FeatureCardDesc) -> NodeId {
        let mut layout = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::px(desc.height));
        layout.flex_shrink = 0.0;
        self.add_with_layout(key, layout, desc)
    }

    pub fn procedural_grid(
        &mut self,
        key: u64,
        desc: unbound_widgets::ProceduralGridDesc,
    ) -> NodeId {
        let mut node_desc = RawNodeDesc::container();
        if desc.rect.width() > 0.0 {
            node_desc = node_desc.width(Dim::px(desc.rect.width()));
        }
        if desc.rect.height() > 0.0 {
            node_desc = node_desc.height(Dim::px(desc.rect.height()));
        }
        self.procedural_grid_with_layout(key, node_desc, desc)
    }

    #[track_caller]
    pub fn procedural_grid_with_layout(
        &mut self,
        key: u64,
        layout: RawNodeDesc,
        desc: unbound_widgets::ProceduralGridDesc,
    ) -> NodeId {
        self.widget(key, layout, WidgetSpec::ProceduralGrid(desc))
    }

    pub fn gradient_surface(
        &mut self,
        key: u64,
        desc: unbound_widgets::GradientSurfaceDesc,
    ) -> NodeId {
        let mut node_desc = RawNodeDesc::container();
        if desc.rect.width() > 0.0 {
            node_desc = node_desc.width(Dim::px(desc.rect.width()));
        }
        if desc.rect.height() > 0.0 {
            node_desc = node_desc.height(Dim::px(desc.rect.height()));
        }
        self.gradient_surface_with_layout(key, node_desc, desc)
    }

    #[track_caller]
    pub fn gradient_surface_with_layout(
        &mut self,
        key: u64,
        layout: RawNodeDesc,
        desc: unbound_widgets::GradientSurfaceDesc,
    ) -> NodeId {
        self.widget(key, layout, WidgetSpec::GradientSurface(desc))
    }

    pub fn checkerboard(&mut self, key: u64, desc: unbound_widgets::CheckerboardDesc) -> NodeId {
        let mut node_desc = RawNodeDesc::container();
        if desc.rect.width() > 0.0 {
            node_desc = node_desc.width(Dim::px(desc.rect.width()));
        }
        if desc.rect.height() > 0.0 {
            node_desc = node_desc.height(Dim::px(desc.rect.height()));
        }
        self.checkerboard_with_layout(key, node_desc, desc)
    }

    #[track_caller]
    pub fn checkerboard_with_layout(
        &mut self,
        key: u64,
        layout: RawNodeDesc,
        desc: unbound_widgets::CheckerboardDesc,
    ) -> NodeId {
        self.widget(key, layout, WidgetSpec::Checkerboard(desc))
    }

    pub fn gizmo(&mut self, key: u64, desc: unbound_widgets::GizmoDesc) -> NodeId {
        self.gizmo_with_preview(key, desc, None, Vec::new())
    }

    #[track_caller]
    pub fn gizmo_with_preview(
        &mut self,
        key: u64,
        desc: unbound_widgets::GizmoDesc,
        preview: Option<(unbound_canvas::Handle, Rect)>,
        guides: Vec<unbound_canvas::SnapGuide>,
    ) -> NodeId {
        let node_desc = RawNodeDesc::container()
            .size(desc.bounds.width().max(0.0), desc.bounds.height().max(0.0));
        self.widget(
            key,
            node_desc,
            WidgetSpec::Gizmo {
                desc,
                preview,
                guides,
            },
        )
    }

    #[track_caller]
    pub fn video_surface(&mut self, key: u64, desc: VideoSurfaceDesc) -> NodeId {
        let node_desc = RawNodeDesc::container().size(desc.size.x.max(0.0), desc.size.y.max(0.0));
        self.widget(key, node_desc, WidgetSpec::VideoSurface(desc))
    }

    #[track_caller]
    pub fn settings_preview_card_with_layout(
        &mut self,
        key: u64,
        layout_desc: RawNodeDesc,
        desc: unbound_widgets::SettingsPreviewCardDesc,
    ) -> NodeId {
        self.widget(key, layout_desc, WidgetSpec::SettingsPreviewCard(desc))
    }

    #[track_caller]
    pub fn corner_preview(&mut self, key: u64, desc: unbound_widgets::CornerPreviewDesc) -> NodeId {
        let size = desc.effective_size();
        let layout = RawNodeDesc::container()
            .size(size.x, size.y)
            .pointer_through();
        self.corner_preview_with_layout(key, layout, desc)
    }

    #[track_caller]
    pub fn corner_preview_with_layout(
        &mut self,
        key: u64,
        layout_desc: RawNodeDesc,
        desc: unbound_widgets::CornerPreviewDesc,
    ) -> NodeId {
        self.add_with_layout(key, layout_desc.pointer_through(), desc)
    }

    #[track_caller]
    pub fn canvas_draw_list(
        &mut self,
        id: u64,
        bounds_hint: Option<Vec2>,
        commands: Vec<Draw2dCommand>,
    ) -> NodeId {
        let mut desc = RawNodeDesc::container();
        if let Some(size) = bounds_hint {
            if size.x.is_finite() && size.y.is_finite() && size.x > 0.0 && size.y > 0.0 {
                desc = desc.size(size.x, size.y);
            }
        }
        self.canvas_draw_list_with_layout(id, desc, bounds_hint, commands)
    }

    pub fn set_canvas_camera(&mut self, camera: Option<CanvasCamera2D>) {
        self.canvas_camera_override = Some(camera);
    }

    #[track_caller]
    pub fn canvas_draw_list_with_layout(
        &mut self,
        id: u64,
        desc: RawNodeDesc,
        bounds_hint: Option<Vec2>,
        commands: Vec<Draw2dCommand>,
    ) -> NodeId {
        self.canvas_draw_list_desc(
            id,
            desc,
            Draw2dListDesc::new(commands).with_bounds_hint(bounds_hint),
        )
    }

    #[track_caller]
    pub fn canvas_draw_list_with_layer(
        &mut self,
        id: u64,
        bounds_hint: Option<Vec2>,
        commands: Vec<Draw2dCommand>,
        pass_layer: unbound_gpu::data::PassLayer,
    ) -> NodeId {
        let mut node_desc = RawNodeDesc::container();
        if let Some(size) = bounds_hint {
            if size.x.is_finite() && size.y.is_finite() && size.x > 0.0 && size.y > 0.0 {
                node_desc = node_desc.size(size.x, size.y);
            }
        }
        let desc = Draw2dListDesc::new(commands)
            .with_bounds_hint(bounds_hint)
            .with_pass_layer(pass_layer);
        self.canvas_draw_list_desc(id, node_desc, desc)
    }

    #[track_caller]
    pub fn canvas_draw_list_desc(
        &mut self,
        id: u64,
        layout_desc: RawNodeDesc,
        desc: Draw2dListDesc,
    ) -> NodeId {
        let depth_z = desc
            .z
            .unwrap_or_else(|| container_depth_z_offset(self.z_base, self.depth));
        self.widget(
            id,
            layout_desc,
            WidgetSpec::CanvasDrawList {
                commands: desc.commands,
                bounds_hint: desc.bounds_hint,
                clip: desc.clip,
                depth_z,
                pass_layer: desc.pass_layer,
                chunk_id: desc.chunk_id,
            },
        )
    }

    pub fn canvas_tile_layer(&mut self, tiles: Vec<CanvasTileDraw>) {
        self.canvas_tile_layer_with_clip(tiles, true);
    }

    pub fn canvas_tile_layer_with_clip(&mut self, tiles: Vec<CanvasTileDraw>, clip: bool) {
        self.canvas_tile_layer_desc(CanvasTileLayerDesc::new(tiles).with_clip(clip));
    }

    pub fn canvas_tile_layer_with_layer(
        &mut self,
        tiles: Vec<CanvasTileDraw>,
        clip: bool,
        pass_layer: unbound_gpu::data::PassLayer,
    ) {
        self.canvas_tile_layer_desc(
            CanvasTileLayerDesc::new(tiles)
                .with_pass_layer(pass_layer)
                .with_clip(clip),
        );
    }

    pub fn canvas_tile_layer_desc(&mut self, desc: CanvasTileLayerDesc) {
        if desc.tiles.is_empty() {
            return;
        }
        let depth_z = desc
            .z
            .unwrap_or_else(|| container_depth_z_offset(self.z_base, self.depth));
        self.pending.push(PendingWidget {
            key: 0,
            node: self.parent,
            spec: WidgetSpec::CanvasTileLayer {
                tiles: desc.tiles,
                clip: desc.clip,
                depth_z,
                pass_layer: desc.pass_layer,
                chunk_id: desc.chunk_id,
            },
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
    }

    #[track_caller]
    pub fn custom_viewport(
        &mut self,
        key: impl KeyDiscriminator,
        desc: unbound_widgets::CustomViewportDesc<'_>,
    ) -> NodeId {
        let width = if desc.size.x.is_finite() {
            desc.size.x.max(0.0)
        } else {
            0.0
        };
        let height = if desc.size.y.is_finite() {
            desc.size.y.max(0.0)
        } else {
            0.0
        };
        let node_desc = RawNodeDesc::container().size(width, height);
        self.custom_viewport_with_layout(key, node_desc, desc)
    }

    pub(crate) fn effective_custom_viewport_z(&self, requested_z: u16) -> u16 {
        let base_depth_z = container_depth_z_offset(self.z_base, self.depth);
        let min_rel_z = base_depth_z.saturating_add(1);
        let band_max = z_band_for_base(self.z_base).max();
        let band_rel_max = band_max.saturating_sub(1).saturating_sub(self.z_base);
        let max_rel_z = if layout_pending::ZResolver::is_portal(self.z_base) {
            band_rel_max.min(layout_pending::ZResolver::CONTAINER_MAX_DEPTH_OFFSET + 1)
        } else {
            band_rel_max
        };
        requested_z.max(min_rel_z).min(max_rel_z)
    }

    #[track_caller]
    pub fn custom_viewport_with_layout(
        &mut self,
        key: impl KeyDiscriminator,
        node_desc: RawNodeDesc,
        desc: unbound_widgets::CustomViewportDesc<'_>,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let effective_z = self.effective_custom_viewport_z(desc.z);
        let spec = build_custom_viewport_spec(&desc, effective_z);
        self.widget(raw_key, node_desc, spec)
    }

    #[track_caller]
    pub fn custom_layout_widget(
        &mut self,
        key: impl KeyDiscriminator,
        node_desc: RawNodeDesc,
        emit: impl FnMut(
            &CustomLayoutEmitContext,
            &mut unbound_widgets::TextCtx<'_>,
        ) -> unbound_widgets::WidgetOutput
        + 'static,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let spec = WidgetSpec::CustomLayoutWidget {
            emitter: CustomLayoutEmitter::new(emit),
            z_offset: 0,
        };
        self.widget(raw_key, node_desc, spec)
    }

    #[track_caller]
    pub fn tree_view(
        &mut self,
        key: u64,
        desc: unbound_widgets::TreeViewDesc,
        state: &mut unbound_widgets::TreeViewState,
    ) -> NodeId {
        let effective_key = self.scoped_key(key);
        let prev_rect = self.widget_rect(effective_key);
        let has_explicit_size = desc.rect.width() > 0.0 && desc.rect.height() > 0.0;
        let mut query_desc = desc.clone();
        if !has_explicit_size {
            query_desc.rect = prev_rect
                .filter(|r| r.width() > 0.0 && r.height() > 0.0)
                .unwrap_or_else(|| self.viewport_rect());
        } else if let Some(prev) = prev_rect {
            if prev.width() > 0.0 && prev.height() > 0.0 {
                query_desc.rect = Rect::new(
                    prev.origin.x,
                    prev.origin.y,
                    prev.width().max(desc.rect.width()),
                    prev.height().max(desc.rect.height()),
                );
            }
        }
        {
            let mut store = self.widget_state.borrow_mut();
            let wheel_offset = store
                .get::<unbound_widgets::ScrollState>(effective_key)
                .map(unbound_widgets::ScrollState::offset);
            let (last_wheel_x, last_wheel_y, prev_truncated) = {
                let sync = store.use_state::<TreeViewScrollSync>(effective_key);
                (
                    sync.last_wheel_x,
                    sync.last_wheel_y,
                    sync.truncated_row_labels.clone(),
                )
            };
            state.replace_truncated_row_labels(prev_truncated);
            if let Some(wheel) = wheel_offset {
                let delta_x: f32 = if desc.horizontal_scroll {
                    wheel.x - last_wheel_x
                } else {
                    0.0
                };
                let delta_y = wheel.y - last_wheel_y;
                if delta_x.abs() > 0.01 || delta_y.abs() > 0.01 {
                    let full_content_h = state.content_height_with_row_height(desc.row_height);
                    let full_content_w = if desc.horizontal_scroll {
                        state.content_width_for_desc(&query_desc)
                    } else {
                        query_desc.rect.size.x
                    };
                    let mut s_desc = unbound_widgets::ScrollViewDesc::new(
                        query_desc.rect,
                        Vec2::new(full_content_w, full_content_h),
                    );
                    if desc.horizontal_scroll {
                        s_desc.axis = unbound_widgets::ScrollAxis::Both;
                    }
                    let target_x = if desc.horizontal_scroll {
                        state.scroll_offset_x() + delta_x
                    } else {
                        0.0
                    };
                    let target_y = state.scroll_offset() + delta_y;
                    state.scroll.jump_to(&s_desc, Vec2::new(target_x, target_y));
                    let synced = state.scroll_offset_xy();
                    let synced_x = if desc.horizontal_scroll {
                        synced.x
                    } else {
                        0.0
                    };
                    let synced_y = synced.y;
                    if let Some(scroll_state) =
                        store.get_mut::<unbound_widgets::ScrollState>(effective_key)
                    {
                        scroll_state.jump_to(&s_desc, Vec2::new(synced_x, synced_y));
                    }
                    let sync = store.use_state::<TreeViewScrollSync>(effective_key);
                    sync.last_wheel_x = synced_x;
                    sync.last_wheel_y = synced_y;
                }
            }
        }
        state.sync_inherited_policies(self.ctx.motion_policy, self.ctx.loading_feedback_policy);
        let needs_continuous = state.has_active_animations(self.ctx.motion_policy);
        let next_wake_ms = state.next_discrete_wake_ms();
        if needs_continuous || next_wake_ms.is_some() {
            let mut anims = self.active_content_animations.borrow_mut();
            if needs_continuous {
                anims.has_continuous = true;
            }
            if let Some(ms) = next_wake_ms {
                anims.record_discrete_wake_ms(ms);
            }
        }
        let hovered_row = state.hovered_row();
        let rows = state
            .rows(&query_desc)
            .into_iter()
            .map(|row| {
                let id = row.row.id;
                let effect = state.row_render_effect(&query_desc, row.item);
                let mut options = state.row_options(id);
                options.opacity = (options.opacity * effect.opacity).clamp(0.0, 1.0);
                TreeViewRowSnapshot {
                    row: row.row,
                    item: row.item,
                    y_offset: state.item_y_with_row_height(row.item, desc.row_height)
                        + effect.y_offset,
                    selected: state.selected.contains(&id),
                    context_target: state.context_target() == Some(id),
                    icon: state.row_icon(id),
                    label: state.row_label(id).map(str::to_owned),
                    divider_before: state.has_row_divider_before(id),
                    options,
                    clip_content_y_range: effect.clip_content_y_range,
                }
            })
            .collect();
        let scroll_x = if desc.horizontal_scroll {
            state.scroll_offset_x()
        } else {
            0.0
        };
        let scroll_y = state.scroll_offset();
        let content_width = if desc.horizontal_scroll {
            state.content_width()
        } else {
            0.0
        };
        let content_height = state.content_height_with_row_height(desc.row_height);
        let has_active_subtree_transitions = state.has_active_subtree_transitions();
        let subtree_transition_settle_revision = state.subtree_transition_settle_revision();
        let collapsing_rows = state
            .active_collapsing_rows(&query_desc)
            .into_iter()
            .map(|c| {
                let id = c.row.id;
                let mut options = c.options;
                options.opacity = (options.opacity * c.opacity).clamp(0.0, 1.0);
                let label = c.label.or_else(|| state.row_label(id).map(str::to_owned));
                let icon = if matches!(c.icon, unbound_widgets::TreeRowIcon::None) {
                    state.row_icon(id)
                } else {
                    c.icon
                };
                TreeViewCollapsingRowSnapshot {
                    row: c.row,
                    y_offset: c.content_y,
                    clip_content_y_range: c.clip_content_y_range,
                    icon,
                    label,
                    options,
                }
            })
            .collect();
        let skeleton_rows = state
            .active_skeleton_rows(&query_desc)
            .into_iter()
            .map(|sk| TreeViewSkeletonRowSnapshot {
                parent_id: sk.parent_id,
                index: sk.index,
                depth: sk.depth,
                y_offset: sk.content_y,
                width_ratio: sk.width_ratio,
                opacity: sk.opacity,
                skeleton_state: sk.skeleton_state,
            })
            .collect();
        let mut node_desc = RawNodeDesc::container();
        if has_explicit_size {
            node_desc = node_desc.size(desc.rect.width(), desc.rect.height());
        } else {
            node_desc = node_desc
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .flex_grow(1.0);
            node_desc.min_width = Dim::px(0.0);
            node_desc.min_height = Dim::px(0.0);
        }
        self.widget(
            key,
            node_desc,
            WidgetSpec::TreeView(Box::new(TreeViewSpec {
                desc,
                scroll_x,
                scroll_y,
                content_width,
                content_height,
                hovered_row,
                rows,
                collapsing_rows,
                skeleton_rows,
                has_active_subtree_transitions,
                subtree_transition_settle_revision,
            })),
        )
    }

    #[track_caller]
    pub fn dag_table(
        &mut self,
        key: u64,
        desc: unbound_widgets::DagTableDesc,
        state: &mut unbound_widgets::DagTableState,
        total_rows: usize,
        max_lanes: u16,
        rows: Vec<DagTableRowInput>,
    ) -> NodeId {
        let effective_key = self.scoped_key(key);
        let prev_rect = self.widget_rect(effective_key);
        let has_explicit_size = desc.rect.width() > 0.0 && desc.rect.height() > 0.0;
        let mut query_desc = desc.clone();
        if !has_explicit_size {
            query_desc.rect = prev_rect
                .filter(|r| r.width() > 0.0 && r.height() > 0.0)
                .unwrap_or_else(|| self.viewport_rect());
        }
        {
            let mut store = self.widget_state.borrow_mut();
            let wheel_y = store
                .get::<unbound_widgets::ScrollState>(effective_key)
                .map(|s| s.offset().y);
            let last_wheel_y = store
                .use_state::<DagTableScrollSync>(effective_key)
                .last_wheel_y;
            if let Some(wy) = wheel_y {
                let delta_y = wy - last_wheel_y;
                if delta_y.abs() > 0.01 {
                    let _ = state.scroll_by_f64(&query_desc, total_rows, f64::from(delta_y));
                    let synced_y = state.scroll_y_f64() as f32;
                    let body = query_desc.body_rect();
                    let total_h = query_desc.virtual_list(total_rows).total_height();
                    let s_desc =
                        unbound_widgets::ScrollViewDesc::new(body, Vec2::new(body.size.x, total_h));
                    if let Some(scroll_state) =
                        store.get_mut::<unbound_widgets::ScrollState>(effective_key)
                    {
                        scroll_state.jump_to(&s_desc, Vec2::new(0.0, synced_y));
                    }
                    store
                        .use_state::<DagTableScrollSync>(effective_key)
                        .last_wheel_y = synced_y;
                }
            }
        }
        let mut node_desc = RawNodeDesc::container();
        if has_explicit_size {
            node_desc = node_desc.size(desc.rect.width(), desc.rect.height());
        } else {
            node_desc = node_desc
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .flex_grow(1.0);
            node_desc.min_width = Dim::px(0.0);
            node_desc.min_height = Dim::px(0.0);
        }
        self.widget(
            key,
            node_desc,
            WidgetSpec::DagTable(Box::new(DagTableSpec {
                desc,
                state: state.clone(),
                total_rows,
                max_lanes,
                rows,
                font_size: 13.0,
                cell_padding_x: 8.0,
                badge_max_column_ratio: unbound_widgets::INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO,
            })),
        )
    }

    #[track_caller]
    pub fn inline_badge_strip(
        &mut self,
        key: u64,
        desc: unbound_widgets::InlineBadgeStripDesc,
    ) -> NodeId {
        let has_explicit_size =
            desc.container_rect.width() > 0.0 && desc.container_rect.height() > 0.0;
        let mut node_desc = RawNodeDesc::container().flags(NodeFlags::POINTER_THROUGH);
        if has_explicit_size {
            node_desc = node_desc.size(desc.container_rect.width(), desc.container_rect.height());
        }
        self.widget(
            key,
            node_desc,
            WidgetSpec::InlineBadgeStrip(Box::new(InlineBadgeStripSpec {
                desc,
                font_size: unbound_widgets::badge::BADGE_FONT_SIZE,
            })),
        )
    }

    #[track_caller]
    pub fn address_bar(
        &mut self,
        key: u64,
        desc: unbound_widgets::AddressBarDesc,
        state: &unbound_widgets::AddressBarState,
    ) -> NodeId {
        let mut node_desc = RawNodeDesc::container();
        if desc.rect.width() > 0.0 {
            node_desc = node_desc.width(Dim::px(desc.rect.width()));
        } else {
            node_desc = node_desc.width(Dim::percent(100.0)).flex_grow(1.0);
            node_desc.min_width = Dim::px(0.0);
        }
        let height = if desc.rect.height() > 0.0 {
            desc.rect.height()
        } else {
            unbound_widgets::ADDRESS_BAR_HEIGHT
        };
        node_desc = node_desc.height(Dim::px(height));
        self.widget(
            key,
            node_desc,
            WidgetSpec::UiWidget(Arc::new(ControlledAddressBarWidget {
                desc,
                external_state: Box::new(state.clone()),
            })),
        )
    }

    #[track_caller]
    pub fn column_header_bar(
        &mut self,
        key: u64,
        desc: unbound_widgets::ColumnHeaderBarDesc,
        state: &unbound_widgets::ColumnHeaderBarState,
    ) -> NodeId {
        let mut node_desc = RawNodeDesc::container();
        if desc.rect.width() > 0.0 {
            node_desc = node_desc.width(Dim::px(desc.rect.width()));
        } else {
            node_desc = node_desc.width(Dim::percent(100.0)).flex_grow(1.0);
            node_desc.min_width = Dim::px(0.0);
        }
        let height = if desc.rect.height() > 0.0 {
            desc.rect.height()
        } else {
            unbound_widgets::COLUMN_HEADER_BAR_HEIGHT
        };
        node_desc = node_desc.height(Dim::px(height));
        self.widget(
            key,
            node_desc,
            WidgetSpec::ColumnHeaderBar(Box::new(ColumnHeaderBarSpec {
                desc,
                state: state.clone(),
            })),
        )
    }

    #[track_caller]
    pub fn minimap(
        &mut self,
        key: u64,
        desc: unbound_widgets::MinimapDesc,
        items: &[unbound_widgets::MinimapItem],
    ) -> NodeId {
        let mut node_desc = RawNodeDesc::container();
        if desc.rect.width() > 0.0 && desc.rect.height() > 0.0 {
            node_desc = node_desc.size(desc.rect.width(), desc.rect.height());
        }
        self.widget(
            key,
            node_desc,
            WidgetSpec::Minimap {
                desc,
                items: items.to_vec(),
            },
        )
    }

    #[inline]
    pub(crate) fn push_owner_scope(&mut self, owner_key: u64) {
        self.owner_scope_stack.push(owner_key);
    }

    #[inline]
    pub(crate) fn pop_owner_scope(&mut self) -> Option<u64> {
        self.owner_scope_stack.pop()
    }

    #[inline]
    #[must_use]
    pub(crate) fn current_owner_scope(&self) -> Option<u64> {
        self.owner_scope_stack.last().copied()
    }

    pub(crate) fn with_owner_scope<R>(
        &mut self,
        owner_key: u64,
        build: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.push_owner_scope(owner_key);
        let result = build(self);
        let _ = self.pop_owner_scope();
        result
    }

    #[must_use]
    pub(crate) fn resolve_layer_tier_z(
        kind: unbound_widgets::overlay::OverlayKind,
        stack_idx: usize,
    ) -> u16 {
        let idx = u16::try_from(stack_idx).unwrap_or(u16::MAX);
        match kind.default_layer_tier() {
            LayerTier::GlobalIsland => {
                let generation = idx.min(u16::from(LayerTier::GLOBAL_ISLAND_MAX_GENERATIONS - 1));
                LayerTier::GLOBAL_ISLAND_BASE
                    .saturating_add(generation.saturating_mul(LayerTier::GLOBAL_ISLAND_STRIDE))
            }
            LayerTier::TransientPopup => {
                let generation = idx.min(u16::from(LayerTier::TRANSIENT_POPUP_MAX_GENERATIONS - 1));
                LayerTier::TRANSIENT_POPUP_BASE
                    .saturating_add(generation.saturating_mul(LayerTier::TRANSIENT_POPUP_STRIDE))
            }
            LayerTier::GlobalNotice => {
                let generation = idx.min(u16::from(LayerTier::GLOBAL_NOTICE_MAX_GENERATIONS - 1));
                LayerTier::GLOBAL_NOTICE_BASE
                    .saturating_add(generation.saturating_mul(LayerTier::GLOBAL_NOTICE_STRIDE))
            }
            LayerTier::ModalStack => {
                let generation = idx.min(u16::from(LayerTier::MODAL_STACK_MAX_GENERATIONS - 1));
                LayerTier::MODAL_STACK_BASE
                    .saturating_add(generation.saturating_mul(LayerTier::MODAL_STACK_STRIDE))
            }
            LayerTier::TopMost => LayerTier::TOP_MOST_TOOLTIP_BASE
                .saturating_add(idx.saturating_mul(LayerTier::TOP_MOST_STRIDE))
                .min(LayerTier::TOP_MOST_MAX),
            other => other.base(),
        }
    }

    #[inline]
    #[must_use]
    pub fn mounted_key(&self, key: u64) -> Option<unbound_widgets::overlay::MountedKey> {
        let effective_key = self.scoped_key(key);
        if self.seen_keys.contains(&effective_key) || self.node_keys.contains_key(&effective_key) {
            Some(unbound_widgets::overlay::MountedKey::from_raw(
                effective_key,
            ))
        } else {
            None
        }
    }

    pub fn with_layer_tier<R>(
        &mut self,
        tier: unbound_abi::LayerTier,
        build: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let prev_z = core::mem::replace(&mut self.z_base, tier.base());
        let out = build(self);
        self.z_base = prev_z;
        out
    }

    pub fn workspace_content(&mut self, build: impl FnOnce(&mut Self)) {
        if self.window_content_overlay.is_occluding_background() {
            self.window_content_overlay.record_workspace_skipped();
            return;
        }
        let start = self.pending.len();
        build(self);
        let end = self.pending.len();
        self.workspace_pending_ranges.push((start, end));
        self.window_content_overlay
            .record_workspace_built(end.saturating_sub(start));
    }

    #[track_caller]
    pub fn command_palette(
        &mut self,
        key: u64,
        mut desc: unbound_widgets::CommandPaletteDesc,
        state: &unbound_widgets::CommandPaletteState,
    ) -> NodeId {
        if !state.open {
            return self.world.root();
        }
        let effective_key = self.scoped_key(key);
        let was_open = self.overlays.stack().contains(effective_key);
        if desc.rect.width() <= 0.0 || desc.rect.height() <= 0.0 {
            let vp = self.viewport_rect();
            let preferred_w = if desc.rect.width() > 0.0 {
                desc.rect.width()
            } else {
                560.0
            };
            desc.rect.size.x = preferred_w;
            desc.rect = if desc.show_group_headers
                || desc.empty_primary_action.is_some()
                || desc.empty_secondary_action.is_some()
            {
                desc.resolve_adaptive_rect_for_state(state, vp)
            } else {
                unbound_widgets::CommandPaletteDesc::resolve_adaptive_rect(
                    preferred_w,
                    state.results().len(),
                    desc.row_height,
                    vp,
                )
            };
        }
        let scope_id = ScopeId::from_raw(effective_key);
        let escape_policy = if state.is_composing() || !state.query().is_empty() {
            unbound_input::EscapePolicy::StrongModal
        } else {
            unbound_input::EscapePolicy::Dismiss
        };
        let entry =
            unbound_widgets::overlay::OverlayEntry::modal(effective_key, desc.rect, scope_id)
                .with_escape_policy(escape_policy);
        let cp_key = command_palette_input_key(key);
        let state_snapshot = state.clone();
        let overlay_node = self.overlay_layer(key, entry, |ov| {
            let cp_node_desc = RawNodeDesc::container().absolute().bounds(
                0.0,
                0.0,
                desc.rect.width().max(1.0),
                desc.rect.height().max(1.0),
            );
            ov.widget(
                cp_key,
                cp_node_desc,
                WidgetSpec::CommandPalette(Box::new(CommandPaletteSpec {
                    desc,
                    state: state_snapshot,
                })),
            );
        });
        if !self.overlays.is_dismissed(effective_key) {
            let scoped_cp_key = self.scoped_key(cp_key);
            let focus_inside = self.focus.focused().is_some_and(|focused| {
                focused.raw() == scoped_cp_key
                    || self
                        .focus
                        .is_focus_within(self.collector.focus_tree(), scope_id)
            });
            if !was_open || !focus_inside {
                self.focus
                    .request_focus(FocusId::new(scoped_cp_key), FocusCause::Programmatic);
            }
        }
        overlay_node
    }

    #[track_caller]
    pub fn virtual_list(
        &mut self,
        key: u64,
        list: &unbound_widgets::VariableVirtualList,
        overscan: usize,
        transition: LayoutTransitionConfig,
        mut item_key: impl FnMut(usize) -> u64,
        mut build_item: impl FnMut(&mut Self, usize, Rect),
    ) -> NodeId {
        let effective_key = self.scoped_key(key);
        let viewport_rect = self
            .widget_rect(effective_key)
            .unwrap_or_else(|| self.viewport_rect());
        let scroll_y = self
            .widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(effective_key)
            .map_or(0.0, |st| st.offset().y)
            .max(0.0);
        let window = list.window(scroll_y, viewport_rect.height(), overscan);

        let mut desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .column()
            .flags(NodeFlags::CLIP | NodeFlags::SCROLL_Y);
        desc.flex_shrink = 0.0;
        let (_, scroll_node) = self.reconcile_node(key, desc, core::panic::Location::caller());
        self.world.set_debug_meta_if_absent(
            scroll_node,
            NodeDebugMeta::new("VirtualList").with_role_name("VirtualList"),
        );
        self.declare_semantic(key, Role::List, "VirtualList");

        let parent_saved = core::mem::replace(&mut self.parent, scroll_node);
        let total_height = list.total_height().max(viewport_rect.height());
        let mut inner_desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::px(total_height));
        inner_desc.flex_shrink = 0.0;
        let content_key = mix_key(effective_key, 0x564C_4354);
        let (_, content_node) =
            self.reconcile_node(content_key, inner_desc, core::panic::Location::caller());

        self.pending.push(PendingWidget {
            key: effective_key,
            node: scroll_node,
            spec: WidgetSpec::ScrollScopeBegin(Box::new(ScrollScopeBeginSpec {
                scroll_key: effective_key,
                content_node,
                axis: unbound_widgets::ScrollAxis::Vertical,
                scrollbar_visibility: unbound_widgets::ScrollBarVisibility::Auto,
                scrollbar_style: unbound_widgets::ScrollBarStyle::DEFAULT,
                persistence: unbound_widgets::ScrollPersistence::Ephemeral,
                viewport_depth_z: container_depth_z_offset(self.z_base, self.depth),
                scrollbar_host_rect: None,
                scrollbar_host_node: None,
                overscroll_behavior: unbound_widgets::OverscrollBehavior::Auto,
            })),
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });

        self.parent = content_node;
        let prev_depth = self.depth;
        self.depth = self.depth.saturating_add(1);
        let lt_scope_node_key = mix_key(effective_key, 0x564C_4C54);
        let lt_scope_desc = RawNodeDesc::container().width(Dim::percent(100.0));
        let z_base = self.z_base;
        let lt_begin_idx = self.pending.len();
        self.pending.push(PendingWidget {
            key: effective_key,
            node: unbound_world::no_node(),
            spec: WidgetSpec::LayoutTransitionScopeBegin {
                scope_key: effective_key,
                config: transition,
            },
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
        let lt_scope_node = self.container(lt_scope_node_key, lt_scope_desc, |scope_ui| {
            for idx in window.first..window.last {
                let y = list.offset_of(idx);
                let h = list.height(idx);
                let item_rect = Rect::new(0.0, y, viewport_rect.width(), h);
                let biz_key = item_key(idx);
                let node_key = mix_key(effective_key, biz_key);
                let item_desc = RawNodeDesc::container().column().absolute().bounds(
                    item_rect.origin.x,
                    item_rect.origin.y,
                    item_rect.width(),
                    item_rect.height(),
                );
                scope_ui.layout_transition_item_with_node_key(
                    node_key,
                    biz_key,
                    item_desc,
                    unbound_anim::LayoutEnterHint::Auto,
                    |row_view| {
                        build_item(row_view, idx, item_rect);
                    },
                );
            }
        });
        self.pending[lt_begin_idx].node = lt_scope_node;
        self.pending.push(PendingWidget {
            key: effective_key,
            node: lt_scope_node,
            spec: WidgetSpec::LayoutTransitionScopeEnd {
                scope_key: effective_key,
            },
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
        self.depth = prev_depth;

        self.pending.push(PendingWidget {
            key: mix_key(effective_key, 0x564C_454E),
            node: scroll_node,
            spec: WidgetSpec::ScrollScopeEnd,
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        self.parent = parent_saved;
        scroll_node
    }

    #[track_caller]
    pub fn virtual_viewport(
        &mut self,
        key: u64,
        layout: RawNodeDesc,
        config: VirtualViewportConfig,
        build_children: impl FnOnce(&mut Self),
    ) -> NodeId {
        let effective_key = self.scoped_key(key);
        let desc = layout.flags(NodeFlags::CLIP);
        let (_, vp_node) = self.reconcile_node(key, desc, core::panic::Location::caller());
        self.world.set_debug_meta_if_absent(
            vp_node,
            NodeDebugMeta::new("VirtualViewport").with_role_name("VirtualViewport"),
        );
        self.declare_semantic(key, Role::ScrollView, "VirtualViewport");

        self.pending.push(PendingWidget {
            key: effective_key,
            node: vp_node,
            spec: WidgetSpec::VirtualViewportScopeBegin {
                viewport_key: effective_key,
                config,
                viewport_depth_z: container_depth_z_offset(self.z_base, self.depth),
            },
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });

        let parent_saved = core::mem::replace(&mut self.parent, vp_node);
        let prev_depth = self.depth;
        self.depth = self.depth.saturating_add(1);
        build_children(self);
        self.depth = prev_depth;
        self.parent = parent_saved;

        self.pending.push(PendingWidget {
            key: mix_key(effective_key, 0x5656_5045),
            node: vp_node,
            spec: WidgetSpec::VirtualViewportScopeEnd,
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        vp_node
    }

    #[track_caller]
    #[expect(clippy::too_many_arguments)]
    pub fn virtual_list_fixed_with(
        &mut self,
        key: u64,
        layout: RawNodeDesc,
        list: &unbound_widgets::FixedVirtualList,
        scrollbar_visibility: unbound_widgets::ScrollBarVisibility,
        scrollbar_style: unbound_widgets::ScrollBarStyle,
        overscan: usize,
        transition: LayoutTransitionConfig,
        mut item_key: impl FnMut(usize) -> u64,
        mut build_item: impl FnMut(&mut Self, usize, Rect),
    ) -> NodeId {
        let effective_key = self.scoped_key(key);
        let viewport_rect = self
            .widget_rect(effective_key)
            .unwrap_or_else(|| self.viewport_rect());
        let scroll_y = self
            .widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(effective_key)
            .map_or(0.0, |st| st.offset().y)
            .max(0.0);
        let visible = list.visible_range(scroll_y, viewport_rect.height(), overscan);

        let mut desc = layout.column().flags(NodeFlags::CLIP | NodeFlags::SCROLL_Y);
        if desc.min_height == Dim::AUTO {
            desc.min_height = Dim::px(0.0);
        }
        let (_, scroll_node) = self.reconcile_node(key, desc, core::panic::Location::caller());
        self.world.set_debug_meta_if_absent(
            scroll_node,
            NodeDebugMeta::new("FixedVirtualList").with_role_name("FixedVirtualList"),
        );
        self.declare_semantic(key, Role::List, "FixedVirtualList");

        let parent_saved = core::mem::replace(&mut self.parent, scroll_node);
        let total_height = list.total_height().max(viewport_rect.height());
        let mut inner_desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::px(total_height));
        inner_desc.flex_shrink = 0.0;
        let content_key = mix_key(effective_key, 0x4656_4354);
        let (_, content_node) =
            self.reconcile_node(content_key, inner_desc, core::panic::Location::caller());

        self.pending.push(PendingWidget {
            key: effective_key,
            node: scroll_node,
            spec: WidgetSpec::ScrollScopeBegin(Box::new(ScrollScopeBeginSpec {
                scroll_key: effective_key,
                content_node,
                axis: unbound_widgets::ScrollAxis::Vertical,
                scrollbar_visibility,
                scrollbar_style,
                persistence: unbound_widgets::ScrollPersistence::Ephemeral,
                viewport_depth_z: container_depth_z_offset(self.z_base, self.depth),
                scrollbar_host_rect: None,
                scrollbar_host_node: None,
                overscroll_behavior: list.overscroll_behavior(),
            })),
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });

        self.parent = content_node;
        let prev_depth = self.depth;
        self.depth = self.depth.saturating_add(1);
        let lt_scope_node_key = mix_key(effective_key, 0x4656_4C54);
        let lt_scope_desc = RawNodeDesc::container().width(Dim::percent(100.0));
        let z_base = self.z_base;
        let lt_begin_idx = self.pending.len();
        self.pending.push(PendingWidget {
            key: effective_key,
            node: unbound_world::no_node(),
            spec: WidgetSpec::LayoutTransitionScopeBegin {
                scope_key: effective_key,
                config: transition,
            },
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
        let lt_scope_node = self.container(lt_scope_node_key, lt_scope_desc, |scope_ui| {
            for idx in visible {
                let item_rect = list.item_rect(idx, viewport_rect.width());
                let biz_key = item_key(idx);
                let node_key = mix_key(effective_key, biz_key);
                let item_desc = RawNodeDesc::container().column().absolute().bounds(
                    item_rect.origin.x,
                    item_rect.origin.y,
                    item_rect.width(),
                    item_rect.height(),
                );
                scope_ui.layout_transition_item_with_node_key(
                    node_key,
                    biz_key,
                    item_desc,
                    unbound_anim::LayoutEnterHint::Auto,
                    |row_view| {
                        build_item(row_view, idx, item_rect);
                    },
                );
            }
        });
        self.pending[lt_begin_idx].node = lt_scope_node;
        self.pending.push(PendingWidget {
            key: effective_key,
            node: lt_scope_node,
            spec: WidgetSpec::LayoutTransitionScopeEnd {
                scope_key: effective_key,
            },
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
        self.depth = prev_depth;

        self.pending.push(PendingWidget {
            key: mix_key(effective_key, 0x4656_454E),
            node: scroll_node,
            spec: WidgetSpec::ScrollScopeEnd,
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        self.parent = parent_saved;
        scroll_node
    }

    #[track_caller]
    pub fn virtual_list_fixed(
        &mut self,
        key: u64,
        list: &unbound_widgets::FixedVirtualList,
        transition: LayoutTransitionConfig,
        item_key: impl FnMut(usize) -> u64,
        build_item: impl FnMut(&mut Self, usize, Rect),
    ) -> NodeId {
        let mut desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::fr(1.0));
        desc.min_height = Dim::px(0.0);
        desc.flex_shrink = 1.0;
        self.virtual_list_fixed_with(
            key,
            desc,
            list,
            unbound_widgets::ScrollBarVisibility::Auto,
            unbound_widgets::ScrollBarStyle::DEFAULT,
            2,
            transition,
            item_key,
            build_item,
        )
    }

    #[track_caller]
    pub fn virtual_masonry(
        &mut self,
        key: u64,
        desc: unbound_widgets::VirtualMasonryDesc,
        items: &[unbound_widgets::virtual_masonry::MasonryItem],
        overscan: f32,
        mut build_item: impl FnMut(&mut Self, usize, Rect),
    ) -> NodeId {
        let effective_key = self.scoped_key(key);
        let viewport_rect = if desc.rect.width() > 0.0 && desc.rect.height() > 0.0 {
            desc.rect
        } else {
            self.widget_rect(effective_key)
                .unwrap_or_else(|| self.viewport_rect())
        };
        let scroll_y = self
            .widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(effective_key)
            .map_or(0.0, |st| st.offset().y)
            .max(0.0);

        let cols = desc.columns.max(1);
        let gap = desc.gap.max(0.0);
        let col_w = ((viewport_rect.width() - gap * (cols.saturating_sub(1) as f32)) / cols as f32)
            .max(1.0);
        let mut col_heights = vec![0.0f32; cols];
        let overscan = overscan.max(0.0);
        let view_top = (scroll_y - overscan).max(0.0);
        let view_bottom = scroll_y + viewport_rect.height() + overscan;
        let mut visible = Vec::new();

        for (idx, item) in items.iter().enumerate() {
            let mut best_col = 0usize;
            let mut best_y = col_heights[0];
            for (c, &h) in col_heights.iter().enumerate().skip(1) {
                if h < best_y {
                    best_y = h;
                    best_col = c;
                }
            }
            let aspect = if item.aspect_ratio.is_finite() && item.aspect_ratio > 0.05 {
                item.aspect_ratio
            } else {
                1.0
            };
            let item_h = (col_w / aspect).max(1.0);
            let x = best_col as f32 * (col_w + gap);
            let y = best_y;
            col_heights[best_col] = y + item_h + gap;
            if y + item_h >= view_top && y <= view_bottom {
                visible.push((idx, Rect::new(x, y, col_w, item_h)));
            }
        }
        let total_height = col_heights
            .into_iter()
            .fold(0.0f32, f32::max)
            .max(viewport_rect.height());

        let mut container_desc = RawNodeDesc::container()
            .column()
            .flags(NodeFlags::CLIP | NodeFlags::SCROLL_Y | NodeFlags::INTERACTIVE);
        if desc.rect.width() > 0.0 && desc.rect.height() > 0.0 {
            container_desc = container_desc.size(desc.rect.width(), desc.rect.height());
        } else {
            container_desc = container_desc
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0));
        }
        let (_, scroll_node) =
            self.reconcile_node(key, container_desc, core::panic::Location::caller());
        self.world.set_debug_meta_if_absent(
            scroll_node,
            NodeDebugMeta::new("VirtualMasonry").with_role_name("VirtualMasonry"),
        );
        self.declare_semantic(key, Role::Grid, "VirtualMasonry");
        if effective_key != 0 {
            let depth_z = container_depth_z_offset(self.z_base, self.depth);
            self.pending.push(PendingWidget {
                key: effective_key,
                node: scroll_node,
                spec: WidgetSpec::InteractiveHit {
                    local_z_offset: depth_z,
                    cursor: CursorKind::Default,
                    receive_ancestor_hover: false,
                    block_ancestor_hover: false,
                    focusable: false,
                    focus_radius: 0.0,
                },
                z_base: self.z_base,
                depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
            });
        }

        let parent_saved = core::mem::replace(&mut self.parent, scroll_node);
        let mut inner_desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::px(total_height));
        inner_desc.flex_shrink = 0.0;
        let content_key = mix_key(effective_key, 0x564D_4354);
        let (_, content_node) =
            self.reconcile_node(content_key, inner_desc, core::panic::Location::caller());

        self.pending.push(PendingWidget {
            key: effective_key,
            node: scroll_node,
            spec: WidgetSpec::ScrollScopeBegin(Box::new(ScrollScopeBeginSpec {
                scroll_key: effective_key,
                content_node,
                axis: unbound_widgets::ScrollAxis::Vertical,
                scrollbar_visibility: unbound_widgets::ScrollBarVisibility::Auto,
                scrollbar_style: unbound_widgets::ScrollBarStyle::DEFAULT,
                persistence: unbound_widgets::ScrollPersistence::Ephemeral,
                viewport_depth_z: container_depth_z_offset(self.z_base, self.depth),
                scrollbar_host_rect: None,
                scrollbar_host_node: None,
                overscroll_behavior: unbound_widgets::OverscrollBehavior::Auto,
            })),
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });

        self.parent = content_node;
        let prev_depth = self.depth;
        self.depth = self.depth.saturating_add(1);
        for (idx, item_rect) in visible {
            let item_key = mix_key(effective_key, items[idx].id ^ (idx as u64));
            let item_desc = RawNodeDesc::container().column().absolute().bounds(
                item_rect.origin.x,
                item_rect.origin.y,
                item_rect.width(),
                item_rect.height(),
            );
            self.container(item_key, item_desc, |cell_view| {
                build_item(cell_view, idx, item_rect);
            });
        }
        self.depth = prev_depth;

        self.pending.push(PendingWidget {
            key: mix_key(effective_key, 0x564D_454E),
            node: scroll_node,
            spec: WidgetSpec::ScrollScopeEnd,
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        if let Some(marquee_rect) = desc.marquee_rect {
            self.pending.push(PendingWidget {
                key: mix_key(effective_key, 0x564D_4D51),
                node: scroll_node,
                spec: WidgetSpec::MarqueeOverlay { marquee_rect },
                z_base: self.z_base,
                depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
            });
        }
        self.parent = parent_saved;
        scroll_node
    }

    #[track_caller]
    pub fn stage_box(
        &mut self,
        key: u64,
        padding: f32,
        gap: f32,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let mut desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::all(padding))
            .gap(gap)
            .radius(unbound_theme::CornerRole::Card.base_radius())
            .fill_token(u32::from(unbound_theme::Token::SURFACE_SUNKEN.raw()))
            .border(u32::from(unbound_theme::Token::OUTLINE.raw()), 1.0);
        desc.flex_shrink = 0.0;
        self.container(key, desc, build)
    }

    #[track_caller]
    pub fn showcase_card(
        &mut self,
        key: u64,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        badges: &[(&str, unbound_widgets::BadgeVariant)],
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let title_str = title.into();
        let subtitle_str = subtitle.into();
        let mut card_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::all(20.0))
            .gap(14.0)
            .radius(unbound_theme::CornerRole::Card.base_radius())
            .fill_token(u32::from(unbound_theme::Token::CARD_BG.raw()))
            .border(u32::from(unbound_theme::Token::CARD_BORDER.raw()), 1.0);
        card_desc.flex_shrink = 0.0;
        self.container(key, card_desc, |card| {
            card.row_between(mix_key(key, 1), |hdr| {
                hdr.col_grow(mix_key(key, 2), 4.0, |titles| {
                    titles.text_primary(mix_key(key, 3), title_str, 16.0, 600);
                    if !subtitle_str.is_empty() {
                        titles.text_muted(mix_key(key, 4), subtitle_str, 12.5);
                    }
                });
                if !badges.is_empty() {
                    hdr.row_center(mix_key(key, 5), 6.0, |pills| {
                        for (idx, (label, variant)) in badges.iter().enumerate() {
                            pills.badge(
                                mix_key(key, 100 + idx as u64),
                                BadgeDesc::label(*label).variant(*variant),
                            );
                        }
                    });
                }
            });
            build(card);
        })
    }

    pub fn page_header(
        &mut self,
        key: u64,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        pills: &[(&str, unbound_widgets::BadgeVariant)],
        actions: impl FnOnce(&mut Self),
    ) -> NodeId {
        let title_str = title.into();
        let subtitle_str = subtitle.into();
        self.col_stretch(key, 4.0, |hdr| {
            hdr.row_between(mix_key(key, 1), |top| {
                top.col_grow(mix_key(key, 2), 6.0, |left| {
                    left.text_primary(
                        mix_key(key, 3),
                        title_str,
                        unbound_theme::typography::font_size::PAGE_TITLE,
                        unbound_theme::typography::weight::SEMIBOLD,
                    );
                    if !subtitle_str.is_empty() {
                        left.text_muted(
                            mix_key(key, 4),
                            subtitle_str,
                            unbound_theme::typography::font_size::CAPTION,
                        );
                    }
                });
                top.row_center(mix_key(key, 5), 8.0, actions);
            });
            if !pills.is_empty() {
                hdr.row_wrap(mix_key(key, 6), 8.0, |row| {
                    for (idx, (label, variant)) in pills.iter().enumerate() {
                        row.badge(
                            mix_key(key, 200 + idx as u64),
                            BadgeDesc::label(*label).variant(*variant),
                        );
                    }
                });
            }
        })
    }

    #[track_caller]
    pub fn drawer_right(
        &mut self,
        scrim_key: u64,
        drawer_key: u64,
        width: f32,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        self.modal(
            StandardModal::drawer_right(scrim_key, drawer_key, width),
            build,
        )
    }

    #[track_caller]
    pub fn drawer_left(
        &mut self,
        scrim_key: u64,
        drawer_key: u64,
        width: f32,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        self.modal(
            StandardModal::drawer_left(scrim_key, drawer_key, width),
            build,
        )
    }

    #[track_caller]
    #[expect(clippy::too_many_arguments)]
    #[inline]
    pub fn navigation_scaffold(
        &mut self,
        key: u64,
        breakpoint: f32,
        sidebar_width: f32,
        drawer_open: bool,
        toggle_key: u64,
        scrim_key: u64,
        build_sidebar: impl FnOnce(&mut Self),
        build_content: impl FnOnce(&mut Self),
    ) -> NodeId {
        let mut sidebar_opt = Some(build_sidebar);
        let mut content_opt = Some(build_content);
        self.navigation_scaffold_dyn(
            key,
            breakpoint,
            sidebar_width,
            drawer_open,
            toggle_key,
            scrim_key,
            &mut |ui| {
                if let Some(f) = sidebar_opt.take() {
                    f(ui);
                }
            },
            &mut |ui| {
                if let Some(f) = content_opt.take() {
                    f(ui);
                }
            },
        )
    }

    #[expect(clippy::too_many_arguments)]
    fn navigation_scaffold_dyn(
        &mut self,
        key: u64,
        breakpoint: f32,
        sidebar_width: f32,
        drawer_open: bool,
        toggle_key: u64,
        scrim_key: u64,
        build_sidebar: &mut dyn FnMut(&mut Self),
        build_content: &mut dyn FnMut(&mut Self),
    ) -> NodeId {
        let effective_breakpoint = if breakpoint.is_finite() && breakpoint > 0.0 {
            breakpoint
        } else {
            unbound_theme::typography::geometry::SETTINGS_NAV_COLLAPSE_BREAKPOINT
        };
        let compact = self.viewport_rect().size.x < effective_breakpoint;
        let mut root_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .gap(0.0);
        root_desc.min_width = Dim::px(0.0);
        root_desc.min_height = Dim::px(0.0);

        self.container(key, root_desc, |root| {
            if !compact {
                let mut sb_wrap = RawNodeDesc::container()
                    .column()
                    .width(Dim::px(sidebar_width.max(180.0)))
                    .height(Dim::percent(100.0))
                    .gap(0.0);
                sb_wrap.flex_shrink = 0.0;
                sb_wrap.min_height = Dim::px(0.0);
                root.container(mix_key(key, 0x51de_0001), sb_wrap, build_sidebar);

                let mut content_wrap = RawNodeDesc::container()
                    .column()
                    .height(Dim::percent(100.0))
                    .gap(0.0);
                content_wrap.flex_grow = 1.0;
                content_wrap.min_width = Dim::px(0.0);
                content_wrap.min_height = Dim::px(0.0);
                root.container(mix_key(key, 0xc017_0001), content_wrap, build_content);
            } else {
                let mut main_col = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .height(Dim::percent(100.0))
                    .gap(0.0);
                main_col.flex_grow = 1.0;
                main_col.min_width = Dim::px(0.0);
                main_col.min_height = Dim::px(0.0);
                root.container(mix_key(key, 0xc017_0002), main_col, |col| {
                    let mut bar_desc = RawNodeDesc::container()
                        .row()
                        .width(Dim::percent(100.0))
                        .align(unbound_abi::Align::Center)
                        .justify(unbound_abi::Justify::FlexStart)
                        .padding(unbound_abi::Edges::ltrb(12.0, 8.0, 12.0, 4.0))
                        .gap(8.0);
                    bar_desc.flex_shrink = 0.0;
                    bar_desc.min_width = Dim::px(0.0);
                    col.container(mix_key(key, 0x709b_0001), bar_desc, |bar| {
                        let toggle_btn = ButtonDesc::label("")
                            .variant(unbound_widgets::ButtonVariant::Subtle)
                            .size(unbound_widgets::ButtonSize::Sm)
                            .shell_icon(unbound_icons::FluentIcon::Menu);
                        let mut btn_layout = RawNodeDesc::container();
                        btn_layout.width = Dim::px(32.0);
                        btn_layout.height = Dim::px(32.0);
                        btn_layout.flex_shrink = 0.0;
                        bar.unscoped(|ui| {
                            ui.declare_semantics(
                                toggle_key,
                                SemanticIntent::new(accesskit::Role::Button, "Toggle navigation")
                                    .with_expanded(drawer_open),
                            );
                            ui.add_with_layout(toggle_key, btn_layout, toggle_btn);
                        });
                    });

                    let mut content_wrap = RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .gap(0.0);
                    content_wrap.flex_grow = 1.0;
                    content_wrap.min_width = Dim::px(0.0);
                    content_wrap.min_height = Dim::px(0.0);
                    col.container(mix_key(key, 0xc017_0003), content_wrap, build_content);
                });

                if drawer_open {
                    root.unscoped(|ui| {
                        ui.drawer_left(
                            scrim_key,
                            mix_key(key, 0xd2a3_0001),
                            sidebar_width,
                            build_sidebar,
                        );
                    });
                }
            }
        })
    }

    #[track_caller]
    pub fn card(
        &mut self,
        key: u64,
        desc: unbound_widgets::CardDesc,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let width_dim = if desc.rect.width() > 0.0 && desc.rect.width().is_finite() {
            Dim::px(desc.rect.width())
        } else {
            Dim::percent(100.0)
        };
        let radius = desc
            .radius
            .max(unbound_theme::CornerRole::Card.base_radius());
        let mut node_desc = RawNodeDesc::container()
            .column()
            .width(width_dim)
            .padding(unbound_abi::Edges::all(16.0))
            .gap(10.0)
            .radius(radius);
        node_desc.min_width = Dim::px(0.0);
        node_desc.flex_shrink = 0.0;
        let effective_key = self.scoped_key(key);
        let insert_idx = self.pending.len();
        let card_z = self.z_base;
        let node = self.container(key, node_desc, build);
        let chrome = unbound_widgets::SurfaceChrome::card(Rect::ZERO, card_z)
            .with_node(effective_key)
            .with_radius(radius)
            .with_shadow(desc.shadow())
            .with_override_opt(desc.surface_override);
        self.pending.insert(
            insert_idx,
            PendingWidget {
                key: effective_key,
                node,
                spec: WidgetSpec::SurfaceChrome(chrome),
                z_base: card_z,
                depth_z: container_depth_z_offset(card_z, self.depth.saturating_sub(1)),
            },
        );
        node
    }

    #[track_caller]
    pub fn panel_stack(
        &mut self,
        key: u64,
        config: PanelStackConfig,
        build: impl FnOnce(&mut PanelStackBuilder<'_>),
    ) -> NodeId {
        let effective_key = self.scoped_key(key);
        let mut builder = PanelStackBuilder::new();
        build(&mut builder);
        let mut entries = builder.entries;
        let items_meta: Vec<unbound_widgets::PanelStackItem> =
            entries.iter().map(|e| e.item.clone()).collect();

        let scroll_raw_key = panel_stack_scroll_key(key);
        let effective_scroll_key = self.scoped_key(scroll_raw_key);
        let context_menu_raw_key = panel_stack_context_menu_key(key);
        let effective_context_menu_key = self.scoped_key(context_menu_raw_key);
        let insertion_line_raw_key = panel_stack_insertion_line_key(key);
        let ghost_overlay_raw_key = panel_stack_ghost_overlay_key(key);
        let live_region_raw_key = panel_stack_live_region_key(key);

        let header_height = config.density.header_height();
        let show_dividers = config.show_dividers;
        let panel_gap = config.effective_panel_gap();
        let viewport_rect = self.viewport_rect();
        let scroll_viewport_rect = self.widget_rect(scroll_raw_key);
        let viewport_height = scroll_viewport_rect
            .map(|r| r.height())
            .filter(|h| h.is_finite() && *h > 0.0)
            .unwrap_or_else(|| viewport_rect.height().max(0.0));
        let stack_rect = scroll_viewport_rect.unwrap_or(viewport_rect);

        let measured_heights: Vec<(String, f32)> = items_meta
            .iter()
            .filter_map(|item| {
                let inner_raw_key = panel_stack_body_inner_key(key, &item.id);
                self.widget_rect(inner_raw_key)
                    .map(|r| r.height())
                    .filter(|h| h.is_finite() && *h > 0.0)
                    .map(|h| (item.id.clone(), h))
            })
            .collect();

        struct DisplayPanelSnapshot {
            entry_idx: usize,
            expanded: bool,
            is_drag_source: bool,
            is_flex: bool,
            panel_hovered: bool,
        }

        let resizable_panels = config.resizable_panels;
        let (
            display_snapshots,
            layout_inputs,
            is_animating,
            live_announcement,
            drag_overlay_info,
            context_menu_snapshot,
            pending_resize_ops,
        ) = {
            let mut store = self.widget_state.borrow_mut();
            let hydration_gen = store.panel_stacks().hydration_generation();
            let persisted_opt = store
                .panel_stacks()
                .get(effective_key, &config.scope)
                .cloned();

            let mut committed_sync: Option<(u64, UiStateScope, PersistedPanelStackState)> = None;
            let result = {
                let ps = store.entry::<PanelStackRuntimeState>(effective_key);
                ps.ensure_hydrated_from(hydration_gen, &config.scope, persisted_opt.as_ref());
                ps.scope = config.scope.clone();
                ps.allow_reorder = config.allow_reorder;
                ps.resizable_panels = resizable_panels;
                ps.density = config.density;
                ps.variant = config.variant;
                ps.labels = config.resolved_labels();
                ps.items = items_meta.clone();
                ps.scroll_key = effective_scroll_key;
                ps.last_layout_viewport_height = viewport_height;
                ps.last_layout_stack_width = stack_rect.width();
                ps.context_menu_owner_key = effective_context_menu_key;
                ps.on_context_menu_items = config.on_context_menu_items.clone();
                ps.on_context_menu_action = config.on_context_menu_action.clone();
                let ordered_ids = ps.state.sync_items(&items_meta);

                for (id, h) in &measured_heights {
                    if let Some(it) = items_meta.iter().find(|it| &it.id == id)
                        && ps.state.is_expanded(it)
                        && ps.state.progress(it) >= 0.99
                    {
                        ps.last_measured_body_heights.insert(id.clone(), *h);
                    }
                }

                let ops: Vec<PanelStackResizeOp> = ps
                    .pending_resize_ops
                    .lock()
                    .map(|mut q| std::mem::take(&mut *q))
                    .unwrap_or_default();
                for op in ops {
                    if !resizable_panels {
                        ps.active_resize_drag = None;
                        break;
                    }
                    match op {
                        PanelStackResizeOp::DragStart {
                            upper_id,
                            lower_id,
                            pointer_y,
                        } => {
                            let upper_item = items_meta.iter().find(|it| it.id == upper_id);
                            let lower_item = items_meta.iter().find(|it| it.id == lower_id);
                            if let (
                                Some(unbound_widgets::PanelSizing::Flex {
                                    weight: def_u,
                                    min_height: min_u,
                                }),
                                Some(unbound_widgets::PanelSizing::Flex {
                                    weight: def_l,
                                    min_height: min_l,
                                }),
                            ) = (upper_item.map(|i| i.sizing), lower_item.map(|i| i.sizing))
                            {
                                let upper_h = measured_heights
                                    .iter()
                                    .find(|(id, _)| id == &upper_id)
                                    .map(|(_, h)| *h)
                                    .or_else(|| {
                                        ps.last_measured_body_heights.get(&upper_id).copied()
                                    })
                                    .unwrap_or(min_u.max(0.0));
                                let lower_h = measured_heights
                                    .iter()
                                    .find(|(id, _)| id == &lower_id)
                                    .map(|(_, h)| *h)
                                    .or_else(|| {
                                        ps.last_measured_body_heights.get(&lower_id).copied()
                                    })
                                    .unwrap_or(min_l.max(0.0));
                                let (effective_min_u, effective_min_l) =
                                    crate::panel_stack::compute_effective_resize_min_bounds(
                                        upper_h + lower_h,
                                        min_u,
                                        min_l,
                                        config.overflow_policy,
                                    );
                                let upper_measured = measured_heights
                                    .iter()
                                    .find(|(id, _)| id == &upper_id)
                                    .map(|(_, h)| *h)
                                    .or_else(|| {
                                        ps.last_measured_body_heights.get(&upper_id).copied()
                                    });
                                let lower_measured = measured_heights
                                    .iter()
                                    .find(|(id, _)| id == &lower_id)
                                    .map(|(_, h)| *h)
                                    .or_else(|| {
                                        ps.last_measured_body_heights.get(&lower_id).copied()
                                    });
                                let upper_max = upper_item
                                    .and_then(|it| it.effective_flex_max_height(upper_measured));
                                let lower_max = lower_item
                                    .and_then(|it| it.effective_flex_max_height(lower_measured));
                                ps.active_resize_drag = Some(PanelStackResizeDrag {
                                    upper_id,
                                    lower_id,
                                    start_pointer_y: pointer_y,
                                    start_upper_height: upper_h,
                                    start_lower_height: lower_h,
                                    upper_min: effective_min_u,
                                    lower_min: effective_min_l,
                                    upper_max,
                                    lower_max,
                                    default_upper_weight: def_u,
                                    default_lower_weight: def_l,
                                });
                            }
                        }
                        PanelStackResizeOp::DragMove {
                            upper_id,
                            lower_id,
                            pointer_y,
                        } => {
                            if let Some(drag) = ps.active_resize_drag.as_ref().cloned()
                                && drag.upper_id == upper_id
                                && drag.lower_id == lower_id
                            {
                                let delta_y = pointer_y - drag.start_pointer_y;
                                let _ = ps.state.resize_flex_pair_clamped(
                                    &drag.upper_id,
                                    &drag.lower_id,
                                    drag.start_upper_height,
                                    drag.start_lower_height,
                                    drag.upper_min,
                                    drag.lower_min,
                                    drag.upper_max,
                                    drag.lower_max,
                                    delta_y,
                                    drag.default_upper_weight,
                                    drag.default_lower_weight,
                                );
                            }
                        }
                        PanelStackResizeOp::DragEnd {
                            upper_id,
                            lower_id,
                            pointer_y,
                        } => {
                            if let Some(drag) = ps.active_resize_drag.take()
                                && drag.upper_id == upper_id
                                && drag.lower_id == lower_id
                            {
                                let delta_y = pointer_y - drag.start_pointer_y;
                                let _ = ps.state.resize_flex_pair_clamped(
                                    &drag.upper_id,
                                    &drag.lower_id,
                                    drag.start_upper_height,
                                    drag.start_lower_height,
                                    drag.upper_min,
                                    drag.lower_min,
                                    drag.upper_max,
                                    drag.lower_max,
                                    delta_y,
                                    drag.default_upper_weight,
                                    drag.default_lower_weight,
                                );
                            }
                        }
                        PanelStackResizeOp::ResetPair { upper_id, lower_id } => {
                            ps.active_resize_drag = None;
                            let _ = ps.state.reset_flex_weight_pair(&upper_id, &lower_id);
                        }
                        PanelStackResizeOp::Nudge {
                            upper_id,
                            lower_id,
                            delta_y,
                        } => {
                            let upper_item = items_meta.iter().find(|it| it.id == upper_id);
                            let lower_item = items_meta.iter().find(|it| it.id == lower_id);
                            if let (
                                Some(unbound_widgets::PanelSizing::Flex {
                                    weight: def_u,
                                    min_height: min_u,
                                }),
                                Some(unbound_widgets::PanelSizing::Flex {
                                    weight: def_l,
                                    min_height: min_l,
                                }),
                            ) = (upper_item.map(|i| i.sizing), lower_item.map(|i| i.sizing))
                            {
                                let upper_h = measured_heights
                                    .iter()
                                    .find(|(id, _)| id == &upper_id)
                                    .map(|(_, h)| *h)
                                    .or_else(|| {
                                        ps.last_measured_body_heights.get(&upper_id).copied()
                                    })
                                    .unwrap_or(min_u.max(0.0));
                                let lower_h = measured_heights
                                    .iter()
                                    .find(|(id, _)| id == &lower_id)
                                    .map(|(_, h)| *h)
                                    .or_else(|| {
                                        ps.last_measured_body_heights.get(&lower_id).copied()
                                    })
                                    .unwrap_or(min_l.max(0.0));
                                let (effective_min_u, effective_min_l) =
                                    crate::panel_stack::compute_effective_resize_min_bounds(
                                        upper_h + lower_h,
                                        min_u,
                                        min_l,
                                        config.overflow_policy,
                                    );
                                let upper_measured = measured_heights
                                    .iter()
                                    .find(|(id, _)| id == &upper_id)
                                    .map(|(_, h)| *h)
                                    .or_else(|| {
                                        ps.last_measured_body_heights.get(&upper_id).copied()
                                    });
                                let lower_measured = measured_heights
                                    .iter()
                                    .find(|(id, _)| id == &lower_id)
                                    .map(|(_, h)| *h)
                                    .or_else(|| {
                                        ps.last_measured_body_heights.get(&lower_id).copied()
                                    });
                                let upper_max = upper_item
                                    .and_then(|it| it.effective_flex_max_height(upper_measured));
                                let lower_max = lower_item
                                    .and_then(|it| it.effective_flex_max_height(lower_measured));
                                let _ = ps.state.resize_flex_pair_clamped(
                                    &upper_id,
                                    &lower_id,
                                    upper_h,
                                    lower_h,
                                    effective_min_u,
                                    effective_min_l,
                                    upper_max,
                                    lower_max,
                                    delta_y,
                                    def_u,
                                    def_l,
                                );
                            }
                        }
                    }
                }
                if let Some((scope, snap)) = ps.take_dirty_persisted() {
                    committed_sync = Some((effective_key, scope, snap));
                }

                ps.header_main_keys.clear();
                ps.header_row_keys.clear();
                ps.hidden_header_body_keys.clear();
                ps.ordered_item_keys.clear();

                let mut snapshots = Vec::with_capacity(ordered_ids.len());
                let mut inputs = Vec::with_capacity(ordered_ids.len());
                let drag_source_id = if unbound_widgets::is_panel_stack_dragging(&ps.state) {
                    ps.state.drag.source_id().map(ToOwned::to_owned)
                } else {
                    None
                };

                for id in &ordered_ids {
                    let Some(entry_idx) = items_meta.iter().position(|it| &it.id == id) else {
                        continue;
                    };
                    let item = &items_meta[entry_idx];
                    let eff_item = self.scoped_key(panel_stack_item_key(key, &item.id));
                    let eff_row = self.scoped_key(panel_stack_header_row_key(key, &item.id));
                    let eff_main = self.scoped_key(panel_stack_header_main_key(key, &item.id));
                    let eff_body_slot = self.scoped_key(panel_stack_body_slot_key(key, &item.id));
                    let eff_body_inner = self.scoped_key(panel_stack_body_inner_key(key, &item.id));
                    ps.header_main_keys.insert(eff_main, item.id.clone());
                    if config.chevron_placement == unbound_widgets::ChevronPlacement::Trailing {
                        let eff_chevron =
                            self.scoped_key(panel_stack_header_chevron_key(key, &item.id));
                        ps.header_main_keys.insert(eff_chevron, item.id.clone());
                    }
                    ps.header_row_keys.insert(eff_row, item.id.clone());
                    if item.header_visibility != unbound_widgets::PanelHeaderVisibility::Visible {
                        ps.hidden_header_body_keys.insert(eff_item, item.id.clone());
                        ps.hidden_header_body_keys
                            .insert(eff_body_slot, item.id.clone());
                        ps.hidden_header_body_keys
                            .insert(eff_body_inner, item.id.clone());
                    }
                    ps.ordered_item_keys.push((item.id.clone(), eff_item));

                    let expanded = ps.state.is_expanded(item);
                    let progress = ps.state.progress(item);
                    let should_build_body = ps.state.should_build_body(item);
                    let measured = ps.last_measured_body_heights.get(&item.id).copied();
                    let panel_hovered = self.ctx.is_hovered(eff_item)
                        || self.ctx.is_hovered(eff_row)
                        || self.ctx.is_hovered(eff_body_slot);
                    let is_drag_source = drag_source_id.as_deref() == Some(item.id.as_str());
                    let hide_header = item.is_header_hidden(expanded);
                    let max_body_height = item.effective_flex_max_height(measured);
                    let effective_sizing = match item.sizing {
                        unbound_widgets::PanelSizing::Flex { weight, min_height }
                            if resizable_panels =>
                        {
                            unbound_widgets::PanelSizing::Flex {
                                weight: ps.state.effective_flex_weight(&item.id, weight),
                                min_height,
                            }
                        }
                        other => other,
                    };
                    let is_flex = matches!(item.sizing, unbound_widgets::PanelSizing::Flex { .. });

                    snapshots.push(DisplayPanelSnapshot {
                        entry_idx,
                        expanded,
                        is_drag_source,
                        is_flex,
                        panel_hovered,
                    });
                    inputs.push(PanelLayoutInput {
                        id: item.id.clone(),
                        sizing: effective_sizing,
                        progress,
                        should_build_body,
                        measured_body_height: measured,
                        max_body_height,
                        hide_header,
                    });
                }

                let drag_overlay = if unbound_widgets::is_panel_stack_dragging(&ps.state) {
                    let source_id = ps.state.drag.source_id().map(str::to_owned);
                    let source_title = source_id
                        .as_deref()
                        .and_then(|sid| items_meta.iter().find(|it| it.id == sid))
                        .map(|it| it.title.clone());
                    let pointer = Some(ps.state.drag.current_pointer());
                    let drop_target: Option<(String, unbound_widgets::reorder::DropPlacement)> = ps
                        .state
                        .drag
                        .drop_target()
                        .map(|t| (t.target_id.clone(), t.placement));
                    Some((source_id, source_title, pointer, drop_target))
                } else {
                    None
                };

                let menu_snap = if ps.context_menu.is_open() {
                    ps.context_menu
                        .current_desc(180.0, 280.0, viewport_rect)
                        .map(|desc| (desc, ps.context_menu.state().clone()))
                } else {
                    None
                };

                (
                    snapshots,
                    inputs,
                    ps.is_any_animating(),
                    ps.state.live_announcement().unwrap_or_default().to_owned(),
                    drag_overlay,
                    menu_snap,
                    Arc::clone(&ps.pending_resize_ops),
                )
            };
            if let Some((sk, scope, snap)) = committed_sync {
                let _ = store.panel_stacks_mut().set(sk, &scope, snap);
            }
            result
        };

        {
            let mut active = self.active_panel_stacks.borrow_mut();
            if !active.contains(&effective_key) {
                active.push(effective_key);
            }
        }
        if is_animating {
            let mut anims = self.active_content_animations.borrow_mut();
            if !anims.panel_stacks.contains(&effective_key) {
                anims.panel_stacks.push(effective_key);
            }
            anims.has_continuous = true;
        }

        let layout_gap =
            if config.variant == unbound_widgets::PanelStackVariant::Sidebar && show_dividers {
                panel_gap + 1.0
            } else {
                panel_gap
            };
        let overflow_policy = config.overflow_policy;
        let layout_plan = crate::panel_stack::compute_panel_stack_layout_with_policy(
            viewport_height,
            header_height,
            layout_gap,
            overflow_policy,
            &layout_inputs,
        );

        let mut opt_entries: Vec<Option<crate::panel_stack::PanelStackEntry<'_>>> =
            entries.drain(..).map(Some).collect();
        let total_panels = display_snapshots.len();
        let variant = config.variant;
        let title_style = config.title_style;
        let density = config.density;
        let drag_handle_visibility = config.drag_handle_visibility;
        let chevron_visibility = config.chevron_visibility;
        let chevron_placement = config.chevron_placement;
        let header_trailing_visibility = config.header_trailing_visibility;
        let allow_reorder = config.allow_reorder;

        let mut outer_desc = RawNodeDesc::container()
            .column()
            .align(unbound_abi::Align::Stretch)
            .width(Dim::percent(100.0))
            .flex_grow(1.0);
        outer_desc.flex_shrink = 1.0;
        outer_desc.min_height = Dim::px(0.0);

        let has_host_context_menu = config.on_context_menu_items.is_some();
        let build_stack = |sv: &mut Self| {
            let mut stack_col_desc = RawNodeDesc::container()
                .column()
                .align(unbound_abi::Align::Stretch)
                .width(Dim::percent(100.0))
                .gap(panel_gap);
            if has_host_context_menu {
                stack_col_desc = stack_col_desc.flags(NodeFlags::INTERACTIVE);
            }
            stack_col_desc.flex_shrink = 0.0;
            sv.container_semantic(
                key,
                stack_col_desc,
                SemanticIntent::new(Role::Group, "Panel stack"),
                |stack| {
                    let mut cursor_y = 0.0_f32;
                    let mut splitter_pairs: Vec<(String, String, f32)> = Vec::new();
                    let is_panel_expanded: Vec<bool> =
                        display_snapshots.iter().map(|s| s.expanded).collect();
                    let is_panel_flex: Vec<bool> =
                        display_snapshots.iter().map(|s| s.is_flex).collect();
                    let display_panel_ids: Vec<String> = display_snapshots
                        .iter()
                        .filter_map(|s| items_meta.get(s.entry_idx).map(|it| it.id.clone()))
                        .collect();

                    for (slot_idx, snap) in display_snapshots.into_iter().enumerate() {
                        let Some(entry) =
                            opt_entries.get_mut(snap.entry_idx).and_then(Option::take)
                        else {
                            continue;
                        };
                        let panel_id = entry.item.id.clone();
                        let item_raw_key = panel_stack_item_key(key, &panel_id);
                        let header_row_raw_key = panel_stack_header_row_key(key, &panel_id);
                        let header_main_raw_key = panel_stack_header_main_key(key, &panel_id);
                        let header_trailing_raw_key =
                            panel_stack_header_trailing_key(key, &panel_id);
                        let header_chevron_raw_key =
                            panel_stack_header_chevron_key(key, &panel_id);
                        let body_slot_raw_key = panel_stack_body_slot_key(key, &panel_id);
                        let body_inner_raw_key = panel_stack_body_inner_key(key, &panel_id);
                        let body_height = layout_plan
                            .body_heights
                            .get(slot_idx)
                            .copied()
                            .unwrap_or(PanelBodySlotHeight::Skipped);

                        let is_card = variant == unbound_widgets::PanelStackVariant::Card;
                        let item_radius = if is_card {
                            unbound_widgets::PANEL_STACK_CORNER_RADIUS
                        } else {
                            0.0
                        };
                        let hide_header = layout_inputs
                            .get(slot_idx)
                            .is_some_and(|inp| inp.hide_header);
                        let mut item_desc = RawNodeDesc::container()
                            .column()
                            .align(unbound_abi::Align::Stretch)
                            .width(Dim::percent(100.0))
                            .radius(item_radius);
                        if entry.item.header_visibility
                            != unbound_widgets::PanelHeaderVisibility::Visible
                        {
                            item_desc = item_desc
                                .flags(NodeFlags::INTERACTIVE)
                                .receive_ancestor_hover();
                        }
                        item_desc.flex_shrink = 0.0;

                        let eff_item_key = stack.scoped_key(item_raw_key);
                        let card_insert_idx = stack.pending.len();
                        let card_z = stack.z_base;
                        let has_sidebar_divider =
                            !is_card && show_dividers && slot_idx + 1 < total_panels;
                        let rendered_body_h = match body_height {
                            PanelBodySlotHeight::Skipped => 0.0,
                            PanelBodySlotHeight::Auto {
                                min_height,
                                max_height,
                            } => {
                                let mut h = measured_heights
                                    .iter()
                                    .find(|(id, _)| id == &panel_id)
                                    .map(|(_, h)| *h)
                                    .unwrap_or(0.0);
                                if let Some(min_h) = min_height {
                                    h = h.max(min_h);
                                }
                                if let Some(max_h) = max_height {
                                    h = h.min(max_h);
                                }
                                h
                            }
                            PanelBodySlotHeight::Fixed { slot_height, .. } => slot_height,
                        };
                        let panel_est_h = (if hide_header { 0.0 } else { header_height })
                            + rendered_body_h
                            + if has_sidebar_divider { 1.0 } else { 0.0 };

                        let item_node = stack.container_semantic(
                            item_raw_key,
                            item_desc,
                            SemanticIntent::new(Role::Group, entry.item.title.clone()),
                            |panel_ui| {
                            if !hide_header {
                            let eff_header_row = panel_ui.scoped_key(header_row_raw_key);
                            let eff_header_main = panel_ui.scoped_key(header_main_raw_key);
                            let eff_header_trailing = panel_ui.scoped_key(header_trailing_raw_key);
                            let header_row_scope_id = unbound_input::derive_scope_id(
                                unbound_input::FocusId::new(eff_header_row),
                                0x5053_4852_5F46_4F43,
                            );
                            let header_focused = panel_ui.ctx.focused == Some(eff_header_main)
                                || panel_ui.ctx.focused == Some(eff_header_trailing)
                                || panel_ui
                                    .focus
                                    .is_focus_within_cached(header_row_scope_id);
                            let is_hover_only_header = entry.item.header_visibility
                                == unbound_widgets::PanelHeaderVisibility::HoverOnly;
                            let header_hover_hidden = entry.item.is_header_hover_hidden(
                                snap.expanded,
                                snap.panel_hovered,
                                snap.is_drag_source,
                                header_focused,
                            );
                            let header_opacity = if header_hover_hidden { 0.0 } else { 1.0 };
                            let row_hovered =
                                !header_hover_hidden && panel_ui.ctx.is_hovered(eff_header_row);
                            let row_pressed = !header_hover_hidden
                                && (snap.is_drag_source
                                    || panel_ui.ctx.is_pressed(eff_header_main));
                            let focus_visual_visible = panel_ui.ctx.window_focused
                                && match panel_ui.focus.visual_policy() {
                                    unbound_input::FocusVisualPolicy::Auto => {
                                        panel_ui.ctx.focus_visible
                                    }
                                    unbound_input::FocusVisualPolicy::Always => true,
                                    unbound_input::FocusVisualPolicy::Never => false,
                                };
                            let row_focus_visible = !header_hover_hidden
                                && focus_visual_visible
                                && header_focused;
                            let row_active = row_hovered
                                || row_pressed
                                || snap.is_drag_source
                                || row_focus_visible;
                            let row_bg_token = match variant {
                                unbound_widgets::PanelStackVariant::Sidebar => {
                                    if row_pressed {
                                        unbound_theme::Token::PRESSED
                                    } else if row_hovered {
                                        unbound_theme::Token::HOVER
                                    } else {
                                        unbound_theme::Token::NONE
                                    }
                                }
                                unbound_widgets::PanelStackVariant::Card => {
                                    if row_pressed {
                                        unbound_theme::Token::CARD_BG_PRESSED
                                    } else if row_hovered {
                                        unbound_theme::Token::CARD_BG_HOVER
                                    } else {
                                        unbound_theme::Token::NONE
                                    }
                                }
                            };
                            let mut row_desc = RawNodeDesc::container()
                                .row()
                                .align(unbound_abi::Align::Center)
                                .width(Dim::percent(100.0))
                                .height(Dim::px(header_height))
                                .radius(unbound_widgets::PANEL_STACK_CORNER_RADIUS);
                            if header_hover_hidden {
                                row_desc = row_desc.flags(NodeFlags::POINTER_THROUGH);
                            } else {
                                row_desc = row_desc
                                    .flags(NodeFlags::INTERACTIVE)
                                    .receive_ancestor_hover();
                            }
                            row_desc.flex_shrink = 0.0;
                            if row_bg_token != unbound_theme::Token::NONE {
                                row_desc = row_desc.fill_token(u32::from(row_bg_token.raw()));
                            }
                            if snap.is_drag_source {
                                row_desc = row_desc
                                    .border(u32::from(unbound_theme::Token::ACCENT.raw()), 1.0);
                            }

                            let build_header_row = |row: &mut ViewBuilder<'_>| {
                                row.focus_scope(FocusScope::new(header_row_scope_id), |row| {
                                    let mut main_desc = RawNodeDesc::container()
                                        .flex_grow(1.0)
                                        .height(Dim::percent(100.0));
                                    main_desc = if header_hover_hidden {
                                        main_desc.flags(NodeFlags::POINTER_THROUGH)
                                    } else {
                                        main_desc
                                            .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE)
                                    };
                                    main_desc.min_width = Dim::px(0.0);
                                    let header_widget =
                                        unbound_widgets::PanelStackHeaderWidget::from_item(
                                            &entry.item,
                                            snap.expanded,
                                        )
                                        .with_allow_reorder(allow_reorder)
                                        .with_dragging(snap.is_drag_source)
                                        .with_density(density)
                                        .with_variant(variant)
                                        .with_title_style(title_style)
                                        .with_drag_handle_visibility(drag_handle_visibility)
                                        .with_chevron_visibility(chevron_visibility)
                                        .with_chevron_placement(chevron_placement)
                                        .with_chevron_active(row_active)
                                        .with_card_chrome(false)
                                        .with_surface_bg(false)
                                        .with_bottom_divider(false)
                                        .with_position_in_set(slot_idx + 1, total_panels);
                                    if !header_hover_hidden
                                        && allow_reorder
                                        && entry.item.draggable
                                    {
                                        let reorder_scope = FocusScope::new(ScopeId::from_raw(
                                            mix_key(header_main_raw_key, 0xF0C0_0001),
                                        ))
                                        .with_shortcut_context(
                                            unbound_input::commands::builtin_contexts::REORDERABLE_ITEM,
                                        );
                                        row.focus_scope(reorder_scope, |scoped| {
                                            scoped.add_with_layout(
                                                header_main_raw_key,
                                                main_desc,
                                                header_widget,
                                            );
                                        });
                                    } else {
                                        row.add_with_layout(
                                            header_main_raw_key,
                                            main_desc,
                                            header_widget,
                                        );
                                    }

                                    if let Some(trailing_fn) = entry.header_trailing {
                                        let mut trailing_desc = RawNodeDesc::container()
                                            .row()
                                            .align(unbound_abi::Align::Center)
                                            .height(Dim::percent(100.0))
                                            .gap(4.0);
                                        if header_hover_hidden {
                                            trailing_desc =
                                                trailing_desc.flags(NodeFlags::POINTER_THROUGH);
                                        }
                                        trailing_desc.flex_shrink = 0.0;
                                        match header_trailing_visibility {
                                            unbound_widgets::HeaderTrailingVisibility::Always => {
                                                row.container(
                                                    header_trailing_raw_key,
                                                    trailing_desc,
                                                    trailing_fn,
                                                );
                                            }
                                            unbound_widgets::HeaderTrailingVisibility::OnHover => {
                                                let trailing_opacity =
                                                    if row_active { 1.0 } else { 0.0 };
                                                row.container_with_opacity(
                                                    header_trailing_raw_key,
                                                    trailing_desc,
                                                    trailing_opacity,
                                                    trailing_fn,
                                                );
                                            }
                                        }
                                    }

                                    if chevron_placement
                                        == unbound_widgets::ChevronPlacement::Trailing
                                    {
                                        let pad_x = density.horizontal_padding();
                                        let mut chevron_desc = RawNodeDesc::container()
                                            .width(Dim::px(
                                                unbound_widgets::PANEL_STACK_CHEVRON_SIZE,
                                            ))
                                            .height(Dim::px(
                                                unbound_widgets::PANEL_STACK_CHEVRON_SIZE,
                                            ))
                                            .margin(unbound_abi::Edges {
                                                left: 4.0,
                                                top: 0.0,
                                                right: pad_x,
                                                bottom: 0.0,
                                            });
                                        chevron_desc = if header_hover_hidden {
                                            chevron_desc.flags(NodeFlags::POINTER_THROUGH)
                                        } else {
                                            chevron_desc.flags(NodeFlags::INTERACTIVE)
                                        };
                                        chevron_desc.flex_shrink = 0.0;
                                        let trailing_chevron =
                                            unbound_widgets::PanelStackTrailingChevronWidget::new(
                                                entry.item.title.clone(),
                                                snap.expanded,
                                            )
                                            .with_collapsible(entry.item.collapsible)
                                            .with_active(row_active)
                                            .with_chevron_visibility(chevron_visibility);
                                        row.add_with_layout(
                                            header_chevron_raw_key,
                                            chevron_desc,
                                            trailing_chevron,
                                        );
                                    }
                                });
                            };

                            if is_hover_only_header {
                                let header_node = panel_ui.container_with_opacity(
                                    header_row_raw_key,
                                    row_desc,
                                    header_opacity,
                                    |row| build_header_row(row),
                                );
                                if !header_hover_hidden {
                                    let intent =
                                        SemanticIntent::new(Role::Group, entry.item.title.clone());
                                    let actual_key = panel_ui
                                        .world
                                        .get(header_node)
                                        .map_or(header_row_raw_key, |n| n.desc.key);
                                    if actual_key != 0 {
                                        panel_ui
                                            .memo_cache
                                            .record_semantic_intent(actual_key, &intent);
                                        panel_ui.semantic_intents.insert(actual_key, intent);
                                    }
                                }
                            } else {
                                panel_ui.container_semantic(
                                    header_row_raw_key,
                                    row_desc,
                                    SemanticIntent::new(Role::Group, entry.item.title.clone()),
                                    |row| build_header_row(row),
                                );
                            }
                            }

                            match body_height {
                                PanelBodySlotHeight::Skipped => {}
                                PanelBodySlotHeight::Auto {
                                    min_height,
                                    max_height,
                                } => {
                                    let mut slot_desc = RawNodeDesc::container()
                                        .column()
                                        .align(unbound_abi::Align::Stretch)
                                        .width(Dim::percent(100.0));
                                    slot_desc.flex_shrink = 0.0;
                                    if let Some(min_h) = min_height {
                                        slot_desc.min_height = Dim::px(min_h);
                                    }
                                    if let Some(max_h) = max_height {
                                        slot_desc.max_height = Dim::px(max_h);
                                        slot_desc = slot_desc.flags(NodeFlags::CLIP);
                                    }
                                    panel_ui.container(body_slot_raw_key, slot_desc, |slot| {
                                        let mut inner_desc = RawNodeDesc::container()
                                            .column()
                                            .align(unbound_abi::Align::Stretch)
                                            .width(Dim::percent(100.0));
                                        inner_desc.flex_shrink = 0.0;
                                        slot.container(body_inner_raw_key, inner_desc, entry.body);
                                    });
                                }
                                PanelBodySlotHeight::Fixed {
                                    slot_height,
                                    target_height,
                                } => {
                                    let mut slot_desc = RawNodeDesc::container()
                                        .column()
                                        .align(unbound_abi::Align::Stretch)
                                        .width(Dim::percent(100.0))
                                        .height(Dim::px(slot_height))
                                        .flags(NodeFlags::CLIP);
                                    slot_desc.flex_shrink = 0.0;
                                    panel_ui.container(body_slot_raw_key, slot_desc, |slot| {
                                        let mut inner_desc = RawNodeDesc::container()
                                            .column()
                                            .align(unbound_abi::Align::Stretch)
                                            .width(Dim::percent(100.0))
                                            .height(Dim::px(target_height));
                                        inner_desc.flex_shrink = 0.0;
                                        slot.container(body_inner_raw_key, inner_desc, entry.body);
                                    });
                                }
                            }

                            if has_sidebar_divider {
                                let div_raw_key = mix_key(item_raw_key, 0xD171_0001);
                                let mut div_desc = RawNodeDesc::container()
                                    .width(Dim::percent(100.0))
                                    .height(Dim::px(1.0));
                                div_desc.flex_shrink = 0.0;
                                panel_ui.add_with_layout(
                                    div_raw_key,
                                    div_desc,
                                    unbound_widgets::DividerDesc::rule(),
                                );
                            }
                        });

                        if is_card {
                            let chrome = unbound_widgets::SurfaceChrome::card(Rect::ZERO, card_z)
                                .with_node(eff_item_key)
                                .with_radius(unbound_widgets::PANEL_STACK_CORNER_RADIUS);
                            stack.pending.insert(
                                card_insert_idx,
                                PendingWidget {
                                    key: eff_item_key,
                                    node: item_node,
                                    spec: WidgetSpec::SurfaceChrome(chrome),
                                    z_base: card_z,
                                    depth_z: container_depth_z_offset(
                                        card_z,
                                        stack.depth.saturating_sub(1),
                                    ),
                                },
                            );
                        }

                        cursor_y += panel_est_h;
                        if resizable_panels
                            && snap.is_flex
                            && snap.expanded
                            && slot_idx + 1 < total_panels
                        {
                            let next_expanded_flex_idx = (slot_idx + 1..total_panels)
                                .find_map(|candidate_idx| {
                                    if !is_panel_expanded.get(candidate_idx).copied().unwrap_or(false)
                                    {
                                        return None;
                                    }
                                    if is_panel_flex.get(candidate_idx).copied().unwrap_or(false) {
                                        Some(Some(candidate_idx))
                                    } else {
                                        Some(None)
                                    }
                                })
                                .flatten();
                            if let Some(lower_idx) = next_expanded_flex_idx
                                && let Some(lower_id) = display_panel_ids.get(lower_idx)
                            {
                                let seam_y = cursor_y + panel_gap * 0.5
                                    - unbound_widgets::SPLIT_HANDLE * 0.5;
                                splitter_pairs.push((panel_id, lower_id.clone(), seam_y));
                            }
                        }
                        cursor_y += panel_gap;
                    }

                    if !splitter_pairs.is_empty() {
                        let splitter_w = stack_rect.width().max(16.0);
                        let sidebar_borderless = variant
                            == unbound_widgets::PanelStackVariant::Sidebar
                            && !show_dividers;
                        let (grip_style, splitter_tokens) = if show_dividers {
                            (
                                unbound_widgets::SplitGripStyle::None,
                                unbound_widgets::SplitterBarTokens::standard(),
                            )
                        } else if sidebar_borderless {
                            (
                                unbound_widgets::SplitGripStyle::None,
                                unbound_widgets::SplitterBarTokens {
                                    track: unbound_theme::Token::NONE,
                                    track_active: unbound_theme::Token::PRIMARY,
                                    grip: unbound_theme::Token::NONE,
                                    grip_active: unbound_theme::Token::PRIMARY,
                                    focus_ring: unbound_theme::Token::FOCUS_RING,
                                },
                            )
                        } else {
                            (
                                unbound_widgets::SplitGripStyle::Pill,
                                unbound_widgets::SplitterBarTokens {
                                    track: unbound_theme::Token::NONE,
                                    track_active: unbound_theme::Token::PRIMARY,
                                    grip: unbound_theme::Token::DIVIDER,
                                    grip_active: unbound_theme::Token::PRIMARY,
                                    focus_ring: unbound_theme::Token::FOCUS_RING,
                                },
                            )
                        };
                        for (upper_id, lower_id, seam_y) in splitter_pairs {
                            let splitter_key = panel_stack_splitter_key(key, &upper_id, &lower_id);
                            let mut bar_desc = RawNodeDesc::container().absolute().bounds(
                                0.0,
                                seam_y.max(0.0),
                                splitter_w,
                                unbound_widgets::SPLIT_HANDLE,
                            );
                            bar_desc.flex_shrink = 0.0;
                            let ops_start = Arc::clone(&pending_resize_ops);
                            let ops_drag = Arc::clone(&pending_resize_ops);
                            let ops_end = Arc::clone(&pending_resize_ops);
                            let ops_dbl = Arc::clone(&pending_resize_ops);
                            let ops_nudge = Arc::clone(&pending_resize_ops);
                            let (u_s, l_s) = (upper_id.clone(), lower_id.clone());
                            let (u_d, l_d) = (upper_id.clone(), lower_id.clone());
                            let (u_e, l_e) = (upper_id.clone(), lower_id.clone());
                            let (u_r, l_r) = (upper_id.clone(), lower_id.clone());
                            let (u_n, l_n) = (upper_id.clone(), lower_id.clone());
                            let bar = unbound_widgets::SplitterBar::vertical()
                                .with_align(unbound_widgets::SplitterLineAlign::Center)
                                .with_grip_style(grip_style)
                                .with_tokens(splitter_tokens)
                                .with_idle_visible(if sidebar_borderless {
                                    false
                                } else {
                                    show_dividers
                                })
                                .with_show_divider(!sidebar_borderless)
                                .with_z(crate::panel_stack::PANEL_STACK_SPLITTER_Z)
                                .with_hit_z(crate::panel_stack::PANEL_STACK_SPLITTER_HIT_Z)
                                .with_a11y_label(format!("Resize {upper_id} and {lower_id}"))
                                .on_drag_start(move |pos| {
                                    if let Ok(mut q) = ops_start.lock() {
                                        q.push(PanelStackResizeOp::DragStart {
                                            upper_id: u_s.clone(),
                                            lower_id: l_s.clone(),
                                            pointer_y: pos.y,
                                        });
                                    }
                                })
                                .on_drag(move |pos| {
                                    if let Ok(mut q) = ops_drag.lock() {
                                        q.push(PanelStackResizeOp::DragMove {
                                            upper_id: u_d.clone(),
                                            lower_id: l_d.clone(),
                                            pointer_y: pos.y,
                                        });
                                    }
                                })
                                .on_drag_end(move |pos| {
                                    if let Ok(mut q) = ops_end.lock() {
                                        q.push(PanelStackResizeOp::DragEnd {
                                            upper_id: u_e.clone(),
                                            lower_id: l_e.clone(),
                                            pointer_y: pos.y,
                                        });
                                    }
                                })
                                .on_double_click(move || {
                                    if let Ok(mut q) = ops_dbl.lock() {
                                        q.push(PanelStackResizeOp::ResetPair {
                                            upper_id: u_r.clone(),
                                            lower_id: l_r.clone(),
                                        });
                                    }
                                })
                                .on_nudge(move |step_px| {
                                    if let Ok(mut q) = ops_nudge.lock() {
                                        q.push(PanelStackResizeOp::Nudge {
                                            upper_id: u_n.clone(),
                                            lower_id: l_n.clone(),
                                            delta_y: step_px,
                                        });
                                    }
                                });
                            stack.add_with_layout(splitter_key, bar_desc, bar);
                        }
                    }

                    let mut live_desc = RawNodeDesc::container()
                        .width(Dim::px(0.0))
                        .height(Dim::px(0.0))
                        .absolute();
                    live_desc.flex_shrink = 0.0;
                    stack.container_semantic(
                        live_region_raw_key,
                        live_desc,
                        SemanticIntent::new(Role::Status, live_announcement)
                            .with_live(Live::Polite),
                        |_| {},
                    );
                });
        };

        let root_node = match overflow_policy {
            crate::panel_stack::PanelStackOverflowPolicy::ScrollOuter => self.scroll_view(
                scroll_raw_key,
                ScrollViewConfig::vertical()
                    .layout(outer_desc)
                    .persistence(config.scroll_persistence),
                build_stack,
            ),
            crate::panel_stack::PanelStackOverflowPolicy::CompressToViewport => {
                let flags = if has_host_context_menu {
                    NodeFlags::CLIP | NodeFlags::INTERACTIVE
                } else {
                    NodeFlags::CLIP
                };
                self.container(scroll_raw_key, outer_desc.flags(flags), build_stack)
            }
        };

        if let Some((source_id, source_title, pointer, drop_target)) = drag_overlay_info {
            if let Some((target_id, placement)) = drop_target {
                let target_eff_key = self.scoped_key(panel_stack_item_key(key, &target_id));
                if let Some(target_rect) = self.widget_rect(target_eff_key) {
                    let line_rect =
                        compute_panel_stack_insertion_line_rect(stack_rect, target_rect, placement);
                    let line_entry = unbound_widgets::overlay::OverlayEntry::tooltip(
                        insertion_line_raw_key,
                        effective_key,
                        line_rect,
                    );
                    self.overlay_layer(insertion_line_raw_key, line_entry, |ov| {
                        let mut desc = RawNodeDesc::container()
                            .width(Dim::percent(100.0))
                            .height(Dim::percent(100.0));
                        desc.flex_shrink = 0.0;
                        ov.add_with_layout(
                            mix_key(insertion_line_raw_key, 0x1),
                            desc,
                            unbound_widgets::ReorderInsertionLineWidget::default(),
                        );
                    });
                }
            }
            if let (Some(title), Some(ptr)) = (source_title, pointer) {
                let ghost_rect = compute_panel_stack_ghost_bar_rect(ptr, stack_rect.width());
                let source_keys: Vec<u64> = source_id
                    .as_deref()
                    .map(|sid| vec![self.scoped_key(panel_stack_item_key(key, sid))])
                    .unwrap_or_default();
                self.mount_drag_snapshot_preview_overlay(
                    ghost_overlay_raw_key,
                    effective_key,
                    &source_keys,
                    1,
                    ptr,
                    ghost_rect,
                    title,
                    None,
                );
            }
        } else {
            self.clear_drag_snapshot_preview(ghost_overlay_raw_key);
        }

        if let Some((menu_desc, menu_state)) = context_menu_snapshot {
            self.context_menu(context_menu_raw_key, menu_desc, &menu_state);
        }

        root_node
    }

    #[track_caller]
    pub fn centered_reading_column(
        &mut self,
        key: u64,
        max_width: f32,
        gap: f32,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let mut outer = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .align(unbound_abi::Align::Center);
        outer.flex_shrink = 0.0;
        self.container(key, outer, |wrap| {
            let mut inner = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .gap(gap);
            inner.max_width = Dim::px(max_width.max(320.0));
            inner.flex_shrink = 0.0;
            wrap.container(mix_key(key, 1), inner, build);
        })
    }

    #[track_caller]
    pub fn panel_card(
        &mut self,
        key: u64,
        padding: f32,
        gap: f32,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let mut desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::all(padding))
            .gap(gap)
            .radius(unbound_theme::CornerRole::Card.base_radius())
            .fill_token(u32::from(unbound_theme::Token::CARD_BG.raw()))
            .border(u32::from(unbound_theme::Token::CARD_BORDER.raw()), 1.0);
        desc.flex_shrink = 0.0;
        self.container(key, desc, build)
    }

    #[track_caller]
    pub fn sunken_box(
        &mut self,
        key: u64,
        padding: f32,
        gap: f32,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let mut desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::all(padding))
            .gap(gap)
            .radius(unbound_theme::CornerRole::Card.base_radius())
            .fill_token(u32::from(unbound_theme::Token::SURFACE_SUNKEN.raw()))
            .border(u32::from(unbound_theme::Token::OUTLINE.raw()), 1.0);
        desc.flex_shrink = 0.0;
        self.container(key, desc, build)
    }

    #[track_caller]
    pub fn settings_card(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::all(0.0))
            .gap(0.0)
            .radius(unbound_theme::CornerRole::Card.base_radius())
            .fill_token(u32::from(unbound_theme::Token::CARD_BG.raw()))
            .border(u32::from(unbound_theme::Token::CARD_BORDER.raw()), 1.0);
        desc.min_width = Dim::px(0.0);
        desc.flex_shrink = 0.0;
        let node = self.container(raw_key, desc, |ui| {
            let mut card = SettingsCard::new(ui, raw_key);
            build(&mut card);
        });
        self.world.set_debug_meta_if_absent(
            node,
            NodeDebugMeta::new("SettingsCard").with_role_name("SettingsCard"),
        );
        node
    }

    #[track_caller]
    pub fn settings_row(&mut self, key: u64, build: impl FnOnce(&mut Self)) -> NodeId {
        let mut desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::ltrb(
                unbound_theme::typography::geometry::SETTINGS_ROW_TEXT_INSET,
                12.0,
                16.0,
                12.0,
            ))
            .gap(2.0);
        desc.flex_shrink = 0.0;
        self.container(key, desc, build)
    }

    #[track_caller]
    pub fn settings_row_with_icon(&mut self, key: u64, build: impl FnOnce(&mut Self)) -> NodeId {
        let mut desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::ltrb(
                unbound_theme::typography::geometry::SETTINGS_ROW_ICON_INSET,
                12.0,
                16.0,
                12.0,
            ))
            .gap(2.0);
        desc.flex_shrink = 0.0;
        self.container(key, desc, build)
    }

    #[track_caller]
    pub fn row_between(&mut self, key: u64, build: impl FnOnce(&mut Self)) -> NodeId {
        let mut desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(unbound_abi::Align::Center)
            .justify(unbound_abi::Justify::SpaceBetween)
            .gap(8.0);
        desc.min_width = Dim::px(0.0);
        desc.flex_shrink = 0.0;
        self.container(key, desc, build)
    }

    pub fn row_space_between_safe(
        &mut self,
        key: impl KeyDiscriminator,
        gap: f32,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(unbound_abi::Align::Center)
            .justify(unbound_abi::Justify::SpaceBetween)
            .gap(gap)
            .flags(NodeFlags::CLIP);
        desc.min_width = Dim::px(0.0);
        desc.flex_shrink = 0.0;
        self.container(raw_key, desc, build)
    }

    fn elide_for_slot(&mut self, slot_key: u64, text: &str, font_size: f32, weight: u16) -> String {
        if text.is_empty() {
            return String::new();
        }
        let Some(rect) = self.widget_rect(slot_key) else {
            return text.to_owned();
        };
        let avail_width = rect.width();
        if !avail_width.is_finite() || avail_width <= 0.0 {
            return text.to_owned();
        }
        let scale = if self.ctx.effective_scale.is_finite() && self.ctx.effective_scale > 0.0 {
            self.ctx.effective_scale
        } else {
            1.0
        };
        let font_scale = if self.ctx.font_scale.is_finite() && self.ctx.font_scale > 0.0 {
            self.ctx.font_scale
        } else {
            1.0
        };
        let mut style = TextStyle::sized(font_size * font_scale * scale);
        style.weight = weight;
        let engine = &mut *self.text_engine;
        let elided = unbound_widgets::elide_text_with_measure(
            text,
            avail_width,
            unbound_widgets::ElideMode::End,
            |candidate| (engine.shape(candidate, &style).width / scale).ceil(),
        );
        elided.display
    }

    pub fn with_state_scope<R>(&mut self, scope_id: u64, build: impl FnOnce(&mut Self) -> R) -> R {
        struct StateScopeExitGuard {
            widget_state: Rc<RefCell<WidgetStateStore>>,
            scope_id: u64,
        }
        impl Drop for StateScopeExitGuard {
            fn drop(&mut self) {
                if let Ok(mut store) = self.widget_state.try_borrow_mut() {
                    store.exit_scope(self.scope_id);
                }
            }
        }

        self.widget_state.borrow_mut().enter_scope(scope_id);
        let _guard = StateScopeExitGuard {
            widget_state: Rc::clone(&self.widget_state),
            scope_id,
        };
        self.scope(scope_id, build)
    }

    pub(crate) fn emit_content_page_with_loading(
        &mut self,
        page_id: u64,
        desc: &ContentTransitionHostDesc,
        gate_snapshot: Option<unbound_widgets::LoadingGateState>,
        policy: unbound_anim::MotionPolicy,
        render_page: &mut dyn FnMut(&mut Self, u64),
    ) {
        let content_ready = gate_snapshot.is_none_or(|gate| gate.content_ready());
        let show_placeholder = gate_snapshot.is_some_and(|gate| gate.show_placeholder());

        if !show_placeholder {
            if content_ready {
                render_page(self, page_id);
            }
            return;
        }

        let Some(gate) = gate_snapshot else {
            return;
        };

        let resolved_preset = if let Some(tier_policy) = desc.effective_loading_tier_policy(page_id)
        {
            match tier_policy.active_visual(gate.tier()) {
                unbound_widgets::LoadingVisualStrategy::Spinner => None,
                unbound_widgets::LoadingVisualStrategy::Skeleton(preset) => Some(preset.clone()),
                unbound_widgets::LoadingVisualStrategy::Custom => {
                    desc.effective_loading_placeholder(page_id)
                }
                unbound_widgets::LoadingVisualStrategy::Escalating { .. } => {
                    desc.effective_loading_placeholder(page_id)
                }
            }
        } else {
            desc.effective_loading_placeholder(page_id)
        };
        let placeholder_desc = unbound_widgets::LoadingPlaceholder::new(Rect::ZERO)
            .with_optional_preset(resolved_preset)
            .with_animated(true)
            .with_opacity(gate.placeholder_opacity())
            .with_label(desc.effective_loading_label(page_id));
        let mut sk_state = *gate.skeleton_state();
        let mut sp_state = *gate.spinner_state();
        if !policy.reduced_motion {
            sk_state.set_phase(self.ctx.shimmer_phase);
            sp_state.set_phase(self.ctx.spinner_phase);
        }
        let placeholder_widget = crate::content_transition::HostLoadingPlaceholderWidget {
            placeholder: placeholder_desc,
            skeleton_state: sk_state,
            spinner_state: sp_state,
            busy: gate.is_busy(),
            policy,
        };

        if !content_ready {
            let mut ph_layout = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0));
            ph_layout.min_width = Dim::px(0.0);
            ph_layout.min_height = Dim::px(0.0);
            ph_layout.flex_grow = 1.0;
            ph_layout.flex_basis = Dim::px(0.0);
            self.add_with_layout(mix_key(page_id, 0x10AD_0001), ph_layout, placeholder_widget);
            return;
        }

        let reveal_offset_y = gate.content_offset_y(policy);
        let reveal_opacity = gate.content_opacity();
        let mut content_layer = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        content_layer.min_width = Dim::px(0.0);
        content_layer.min_height = Dim::px(0.0);
        content_layer.flex_grow = 1.0;
        content_layer.flex_basis = Dim::px(0.0);
        if reveal_offset_y.abs() > 1e-4 {
            content_layer = content_layer.transform([1.0, 0.0, 0.0, 1.0, 0.0, reveal_offset_y]);
        }
        let content_key = mix_key(page_id, 0x10AD_0002);
        if reveal_opacity < 1.0 {
            self.container_with_opacity(content_key, content_layer, reveal_opacity, |ui| {
                render_page(ui, page_id);
            });
        } else {
            self.container(content_key, content_layer, |ui| {
                render_page(ui, page_id);
            });
        }

        let ph_layout = RawNodeDesc::container()
            .absolute()
            .inset(unbound_abi::Edges::all(0.0))
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        self.add_with_layout(mix_key(page_id, 0x10AD_0003), ph_layout, placeholder_widget);
    }

    #[track_caller]
    pub fn tab_content_host(
        &mut self,
        key: impl KeyDiscriminator,
        pages: Vec<ContentPageSpec>,
        active_page_id: u64,
        render_page: impl FnMut(&mut Self, u64),
    ) -> NodeId {
        self.content_transition_host(
            key,
            ContentTransitionHostDesc::tabs(pages, active_page_id),
            render_page,
        )
    }

    #[track_caller]
    pub fn navigation_content_host(
        &mut self,
        key: impl KeyDiscriminator,
        pane_mode: unbound_widgets::NavigationViewPaneDisplayMode,
        pages: Vec<ContentPageSpec>,
        active_page_id: u64,
        render_page: impl FnMut(&mut Self, u64),
    ) -> NodeId {
        self.content_transition_host(
            key,
            ContentTransitionHostDesc::navigation(pages, active_page_id, pane_mode),
            render_page,
        )
    }

    #[track_caller]
    pub fn navigation_content_page(
        &mut self,
        key: u64,
        scroll_persistence: unbound_widgets::ScrollPersistence,
        config: NavigationContentPageConfig,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let mut scroll_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .padding(config.padding);
        scroll_desc.flex_grow = 1.0;
        scroll_desc.min_width = Dim::px(0.0);
        scroll_desc.min_height = Dim::px(0.0);

        self.scroll_view(
            key,
            crate::ScrollViewConfig::vertical()
                .layout(scroll_desc)
                .persistence(scroll_persistence),
            |sv| {
                if config.centered {
                    let mut center_desc = RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .align(unbound_abi::Align::Center);
                    center_desc.min_width = Dim::px(0.0);
                    center_desc.flex_shrink = 0.0;
                    sv.container(mix_key(key, 0xc317_e201), center_desc, |center| {
                        let clamped_max = if config.max_width.is_finite() && config.max_width > 0.0
                        {
                            config.max_width
                        } else {
                            unbound_theme::typography::geometry::READABLE_FORM_MAX_WIDTH
                        };
                        let mut inner_desc = RawNodeDesc::container()
                            .column()
                            .width(Dim::percent(100.0))
                            .gap(config.gap);
                        inner_desc.max_width = Dim::px(clamped_max);
                        inner_desc.min_width = Dim::px(0.0);
                        inner_desc.flex_shrink = 0.0;
                        center.container(mix_key(key, 0xc317_e202), inner_desc, build);
                    });
                } else {
                    let mut full_desc = RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .gap(config.gap);
                    full_desc.min_width = Dim::px(0.0);
                    full_desc.flex_shrink = 0.0;
                    sv.container(mix_key(key, 0xc317_e203), full_desc, build);
                }
            },
        )
    }

    #[track_caller]
    pub fn navigation_content_page_default(
        &mut self,
        key: u64,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        self.navigation_content_page(
            key,
            unbound_widgets::ScrollPersistence::Ephemeral,
            NavigationContentPageConfig::default(),
            build,
        )
    }

    #[track_caller]
    pub fn navigation_content_host_with_header(
        &mut self,
        key: impl KeyDiscriminator,
        content_desc: ContentTransitionHostDesc,
        build_header: impl FnOnce(&mut Self),
        render_page: impl FnMut(&mut Self, u64),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let header_key = mix_key(raw_key, 0x4ead_57a7);
        let host_key = mix_key(raw_key, 0xc017_72a5);

        let mut col_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .gap(0.0);
        col_desc.flex_grow = 1.0;
        col_desc.min_width = Dim::px(0.0);
        col_desc.min_height = Dim::px(0.0);

        self.container(raw_key, col_desc, |col| {
            let mut header_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .gap(0.0);
            header_desc.flex_shrink = 0.0;
            header_desc.min_width = Dim::px(0.0);
            col.container(header_key, header_desc, build_header);

            col.content_transition_host(host_key, content_desc, render_page);
        })
    }

    #[track_caller]
    #[expect(clippy::too_many_arguments)]
    pub fn navigation_scaffold_with_static_header(
        &mut self,
        key: u64,
        breakpoint: f32,
        sidebar_width: f32,
        drawer_open: bool,
        toggle_key: u64,
        scrim_key: u64,
        content_desc: ContentTransitionHostDesc,
        build_sidebar: impl FnOnce(&mut Self),
        build_header: impl FnOnce(&mut Self),
        render_page: impl FnMut(&mut Self, u64),
    ) -> NodeId {
        let pane_key = mix_key(key, 0x57a7_4ead);
        self.navigation_scaffold(
            key,
            breakpoint,
            sidebar_width,
            drawer_open,
            toggle_key,
            scrim_key,
            build_sidebar,
            |content_ui| {
                content_ui.navigation_content_host_with_header(
                    pane_key,
                    content_desc,
                    build_header,
                    render_page,
                );
            },
        )
    }

    #[track_caller]
    pub fn loading_scope_default(
        &mut self,
        key: impl KeyDiscriminator,
        loading: bool,
        preset: Option<unbound_widgets::SkeletonPreset>,
        content: impl FnOnce(&mut Self),
    ) -> NodeId {
        let default_policy = self.ctx.loading_feedback_policy;
        let tier_policy = match preset {
            Some(p) => unbound_widgets::LoadingTierPolicy::from_policy_skeleton(default_policy, p),
            None => unbound_widgets::LoadingTierPolicy::from_policy_spinner(default_policy),
        };
        self.loading_scope(key, loading, tier_policy, content)
    }

    #[track_caller]
    pub fn loading_scope(
        &mut self,
        key: impl KeyDiscriminator,
        loading: bool,
        policy: unbound_widgets::LoadingTierPolicy,
        content: impl FnOnce(&mut Self),
    ) -> NodeId {
        self.loading_scope_with_custom(
            key,
            loading,
            policy,
            |ui| {
                ui.spinner(
                    0x10AD_C001u64,
                    unbound_widgets::SpinnerDesc::spinning(Rect::new(0.0, 0.0, 24.0, 24.0)),
                );
            },
            content,
        )
    }

    #[track_caller]
    pub fn loading_scope_with_custom(
        &mut self,
        key: impl KeyDiscriminator,
        loading: bool,
        policy: unbound_widgets::LoadingTierPolicy,
        custom_placeholder: impl FnOnce(&mut Self),
        content: impl FnOnce(&mut Self),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let scope_key = self.scoped_key(raw_key);
        let motion = self.ctx.motion_policy;

        let (gate, needs_continuous, next_wake_ms) = {
            let mut store = self.widget_state.borrow_mut();
            let scope_state =
                store.use_state_or_init::<LoadingScopeState>(scope_key, LoadingScopeState::new);
            let gate = scope_state.sync(loading, &policy, motion);
            (
                gate,
                scope_state.needs_continuous_animation(motion),
                scope_state.next_discrete_wake_ms(),
            )
        };

        if needs_continuous || next_wake_ms.is_some() {
            let mut anims = self.active_content_animations.borrow_mut();
            anims.loading_scopes.push(scope_key);
            if needs_continuous {
                anims.has_continuous = true;
            }
            if let Some(ms) = next_wake_ms {
                anims.record_discrete_wake_ms(ms);
            }
        }

        let mut outer_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        outer_desc.min_width = Dim::px(0.0);
        outer_desc.min_height = Dim::px(0.0);
        outer_desc.flex_grow = 1.0;

        let shimmer_phase = self.ctx.shimmer_phase;
        let spinner_phase = self.ctx.spinner_phase;

        self.container(raw_key, outer_desc, |scope_ui| {
            let content_ready = gate.content_ready();
            let show_placeholder = gate.show_placeholder();

            if !show_placeholder {
                if content_ready {
                    content(scope_ui);
                }
                return;
            }

            let active_visual = policy.active_visual(gate.tier());
            let is_custom = matches!(
                active_visual,
                unbound_widgets::LoadingVisualStrategy::Custom
            );

            let build_placeholder_widget = |opacity: f32| {
                let resolved_preset = match active_visual {
                    unbound_widgets::LoadingVisualStrategy::Skeleton(preset) => {
                        Some(preset.clone())
                    }
                    unbound_widgets::LoadingVisualStrategy::Spinner
                    | unbound_widgets::LoadingVisualStrategy::Custom
                    | unbound_widgets::LoadingVisualStrategy::Escalating { .. } => None,
                };
                let placeholder_desc = unbound_widgets::LoadingPlaceholder::new(Rect::ZERO)
                    .with_optional_preset(resolved_preset)
                    .with_animated(true)
                    .with_opacity(opacity);
                let mut sk_state = *gate.skeleton_state();
                let mut sp_state = *gate.spinner_state();
                if !motion.reduced_motion {
                    sk_state.set_phase(shimmer_phase);
                    sp_state.set_phase(spinner_phase);
                }
                crate::content_transition::HostLoadingPlaceholderWidget {
                    placeholder: placeholder_desc,
                    skeleton_state: sk_state,
                    spinner_state: sp_state,
                    busy: gate.is_busy(),
                    policy: motion,
                }
            };

            if !content_ready {
                if is_custom {
                    custom_placeholder(scope_ui);
                } else {
                    let mut ph_layout = RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .height(Dim::percent(100.0));
                    ph_layout.min_width = Dim::px(0.0);
                    ph_layout.min_height = Dim::px(0.0);
                    ph_layout.flex_grow = 1.0;
                    scope_ui.add_with_layout(
                        mix_key(raw_key, 0x10AD_5001),
                        ph_layout,
                        build_placeholder_widget(gate.placeholder_opacity()),
                    );
                }
                return;
            }

            let reveal_offset_y = gate.content_offset_y(motion);
            let reveal_opacity = gate.content_opacity();
            let mut content_layer = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0));
            content_layer.min_width = Dim::px(0.0);
            content_layer.min_height = Dim::px(0.0);
            content_layer.flex_grow = 1.0;
            if reveal_offset_y.abs() > 1e-4 {
                content_layer = content_layer.transform([1.0, 0.0, 0.0, 1.0, 0.0, reveal_offset_y]);
            }
            let content_key = mix_key(raw_key, 0x10AD_5002);
            if reveal_opacity < 1.0 {
                scope_ui.container_with_opacity(
                    content_key,
                    content_layer,
                    reveal_opacity,
                    content,
                );
            } else {
                scope_ui.container(content_key, content_layer, content);
            }

            let ph_layout = RawNodeDesc::container()
                .absolute()
                .inset(unbound_abi::Edges::all(0.0))
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0));
            if is_custom {
                scope_ui.container_with_opacity(
                    mix_key(raw_key, 0x10AD_5003),
                    ph_layout,
                    gate.placeholder_opacity(),
                    custom_placeholder,
                );
            } else {
                scope_ui.add_with_layout(
                    mix_key(raw_key, 0x10AD_5003),
                    ph_layout,
                    build_placeholder_widget(gate.placeholder_opacity()),
                );
            }
        })
    }

    #[must_use]
    pub(crate) fn build_redaction_mode_for_scope(
        policy: unbound_anim::MotionPolicy,
        shimmer_phase: f32,
    ) -> unbound_widgets::RedactionMode {
        let animated = !policy.should_snap_for(unbound_anim::MotionCategory::Decorative, false);
        unbound_widgets::RedactionMode::from_motion_policy(
            policy,
            animated.then_some(shimmer_phase),
        )
    }

    #[must_use]
    pub(crate) fn build_redaction_status_intent(
        label: impl Into<String>,
        busy: bool,
    ) -> SemanticIntent {
        let mut intent = SemanticIntent::new(Role::Status, label).with_live(Live::Polite);
        if busy {
            intent = intent.with_value("busy").with_tag("busy");
        }
        intent
    }

    #[track_caller]
    pub fn redacted_skeleton_scope(
        &mut self,
        key: impl KeyDiscriminator,
        loading: bool,
        policy: unbound_widgets::LoadingTierPolicy,
        status_label: impl Into<String>,
        content: impl FnOnce(&mut Self),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let scope_key = self.scoped_key(raw_key);
        let motion = self.ctx.motion_policy;

        let (gate, needs_continuous, next_wake_ms) = {
            let mut store = self.widget_state.borrow_mut();
            let scope_state =
                store.use_state_or_init::<LoadingScopeState>(scope_key, LoadingScopeState::new);
            let gate = scope_state.sync(loading, &policy, motion);
            (
                gate,
                scope_state.needs_continuous_animation(motion),
                scope_state.next_discrete_wake_ms(),
            )
        };

        if needs_continuous || next_wake_ms.is_some() {
            let mut anims = self.active_content_animations.borrow_mut();
            anims.loading_scopes.push(scope_key);
            if needs_continuous {
                anims.has_continuous = true;
            }
            if let Some(ms) = next_wake_ms {
                anims.record_discrete_wake_ms(ms);
            }
        }

        let mut outer_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        outer_desc.min_width = Dim::px(0.0);
        outer_desc.min_height = Dim::px(0.0);
        outer_desc.flex_grow = 1.0;

        let show_placeholder = gate.show_placeholder();
        let content_ready = gate.content_ready();
        let shimmer_phase = self.ctx.shimmer_phase;

        if !show_placeholder {
            return self.container(raw_key, outer_desc, |scope_ui| {
                if content_ready {
                    content(scope_ui);
                }
            });
        }

        let status_intent = Self::build_redaction_status_intent(status_label, gate.is_busy());
        let mode = Self::build_redaction_mode_for_scope(motion, shimmer_phase);

        self.container_semantic(raw_key, outer_desc, status_intent, |scope_ui| {
            struct RedactionGuard<'v, 'a> {
                view: &'v mut ViewBuilder<'a>,
                anchor_node: NodeId,
                z_base: u16,
                depth_z: u16,
            }

            impl Drop for RedactionGuard<'_, '_> {
                fn drop(&mut self) {
                    self.view.collector.pop_redaction();
                    self.view.pending.push(PendingWidget {
                        key: 0,
                        node: self.anchor_node,
                        spec: WidgetSpec::RedactionScopeEnd,
                        z_base: self.z_base,
                        depth_z: self.depth_z,
                    });
                }
            }

            let z_base = scope_ui.z_base;
            let depth_z = container_depth_z_offset(z_base, scope_ui.depth.saturating_sub(1));
            let anchor_node = scope_ui.parent;
            scope_ui.pending.push(PendingWidget {
                key: 0,
                node: anchor_node,
                spec: WidgetSpec::RedactionScopeBegin { mode },
                z_base,
                depth_z,
            });
            scope_ui.collector.push_redaction(mode);
            let guard = RedactionGuard {
                view: scope_ui,
                anchor_node,
                z_base,
                depth_z,
            };
            content(guard.view);
        })
    }

    #[track_caller]
    pub fn skeleton_preset(
        &mut self,
        key: impl KeyDiscriminator,
        preset: unbound_widgets::SkeletonPreset,
        animated: bool,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let policy = self.ctx.motion_policy;
        let shared_phase = (!policy
            .should_snap_for(unbound_anim::MotionCategory::Decorative, false))
        .then_some(self.ctx.shimmer_phase);
        let mut layout = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        layout.min_width = Dim::px(0.0);
        layout.min_height = Dim::px(0.0);
        layout.flex_grow = 1.0;
        self.add_with_layout(
            raw_key,
            layout,
            SkeletonPresetWidget::new(preset, animated, policy).with_shared_phase(shared_phase),
        )
    }

    #[track_caller]
    pub fn skeleton_box(
        &mut self,
        key: impl KeyDiscriminator,
        mut desc: unbound_widgets::SkeletonDesc,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let policy = self.ctx.motion_policy;
        if desc.shared_phase.is_none()
            && !policy.should_snap_for(unbound_anim::MotionCategory::Decorative, false)
        {
            desc = desc.with_shared_phase(Some(self.ctx.shimmer_phase));
        }
        let mut layout = RawNodeDesc::container();
        if desc.rect.width() > 0.0 && desc.rect.width().is_finite() {
            layout.width = Dim::px(desc.rect.width());
        }
        if desc.rect.height() > 0.0 && desc.rect.height().is_finite() {
            layout.height = Dim::px(desc.rect.height());
        }
        self.add_with_layout(raw_key, layout, SkeletonBoxWidget::new(desc, policy))
    }

    #[track_caller]
    pub fn skeleton_row(
        &mut self,
        key: impl KeyDiscriminator,
        width: f32,
        height: f32,
        radius: f32,
    ) -> NodeId {
        let desc = unbound_widgets::SkeletonDesc::new(Rect::new(
            0.0,
            0.0,
            width.max(0.0),
            height.max(1.0),
        ))
        .with_radius(radius.max(0.0))
        .animated();
        self.skeleton_box(key, desc)
    }

    #[track_caller]
    pub fn skeleton_circle(&mut self, key: impl KeyDiscriminator, diameter: f32) -> NodeId {
        let size = diameter.max(1.0);
        let desc = unbound_widgets::SkeletonDesc::new(Rect::new(0.0, 0.0, size, size))
            .with_radius(size * 0.5)
            .animated();
        self.skeleton_box(key, desc)
    }

    #[track_caller]
    pub fn skeleton_text(
        &mut self,
        key: impl KeyDiscriminator,
        lines: usize,
        line_height: f32,
        gap: f32,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let count = lines.max(1);
        let lh = line_height.max(4.0);
        let radius = (lh * 0.35).min(6.0);
        let col_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .gap(gap.max(0.0));
        self.container(raw_key, col_desc, |col| {
            for idx in 0..count {
                let is_last = count > 1 && idx + 1 == count;
                let width_pct = if is_last { 65.0 } else { 100.0 };
                let policy = col.ctx.motion_policy;
                let mut desc = unbound_widgets::SkeletonDesc::new(Rect::new(0.0, 0.0, 0.0, lh))
                    .with_radius(radius)
                    .animated();
                if policy.effective_enabled(unbound_anim::MotionCategory::Decorative) {
                    desc = desc.with_shared_phase(Some(col.ctx.shimmer_phase));
                }
                let layout = RawNodeDesc::container()
                    .width(Dim::percent(width_pct))
                    .height(Dim::px(lh));
                col.add_with_layout(
                    mix_key(raw_key, 0x5E7E_0000u64 ^ (idx as u64)),
                    layout,
                    SkeletonBoxWidget::new(desc, policy),
                );
            }
        })
    }

    #[track_caller]
    pub fn spinner(
        &mut self,
        key: impl KeyDiscriminator,
        desc: unbound_widgets::SpinnerDesc,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let policy = self.ctx.motion_policy;
        let shared_phase = policy
            .effective_enabled(unbound_anim::MotionCategory::Decorative)
            .then_some(self.ctx.spinner_phase);
        if desc.is_spinning() {
            return self.add(raw_key, desc);
        }
        let mut layout = RawNodeDesc::container();
        let w = if desc.rect.width() > 0.0 && desc.rect.width().is_finite() {
            desc.rect.width()
        } else {
            24.0
        };
        let h = if desc.rect.height() > 0.0 && desc.rect.height().is_finite() {
            desc.rect.height()
        } else {
            24.0
        };
        layout.width = Dim::px(w);
        layout.height = Dim::px(h);
        self.add_with_layout(
            raw_key,
            layout,
            SpinnerWidget::new(desc, true, policy).with_shared_phase(shared_phase),
        )
    }

    pub fn win11_breadcrumb_header(
        &mut self,
        key: impl KeyDiscriminator,
        segments: &[&str],
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut row_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(unbound_abi::Align::Center)
            .gap(8.0)
            .flags(NodeFlags::CLIP);
        row_desc.min_width = Dim::px(0.0);
        row_desc.flex_grow = 1.0;
        row_desc.flex_shrink = 1.0;

        let title_size = unbound_theme::typography::font_size::PAGE_TITLE;
        let semibold = unbound_theme::typography::weight::SEMIBOLD;

        self.container(raw_key, row_desc, |ui| {
            let count = segments.len();
            for (idx, segment) in segments.iter().enumerate() {
                let is_last = idx + 1 == count;
                if is_last {
                    let last_slot_key = mix_key(raw_key, 0xb2ea_1a58 ^ (idx as u64));
                    let display_segment =
                        ui.elide_for_slot(last_slot_key, segment, title_size, semibold);
                    let mut last_desc = RawNodeDesc::container()
                        .row()
                        .align(unbound_abi::Align::Center)
                        .flags(NodeFlags::CLIP);
                    last_desc.min_width = Dim::px(0.0);
                    last_desc.flex_grow = 1.0;
                    last_desc.flex_shrink = 1.0;
                    ui.container(last_slot_key, last_desc, |slot| {
                        let mut style = TextStyle::sized(title_size);
                        style.weight = semibold;
                        slot.text_elided(
                            mix_key(raw_key, 0xb2ea_1a57 ^ (idx as u64)),
                            display_segment,
                            style,
                            unbound_theme::Token::TEXT_PRIMARY,
                        );
                    });
                } else {
                    let seg_key = win11_breadcrumb_segment_key(raw_key, idx);
                    let effective_seg_key = if !ui.key_scope.is_root() && seg_key != 0 {
                        ui.key_scope.key(seg_key)
                    } else {
                        seg_key
                    };
                    let is_hovered = ui.ctx.hovered == Some(effective_seg_key);
                    let is_pressed = ui.ctx.pressed == Some(effective_seg_key);
                    let mut seg_actions = A11yActions::single(A11yAction::Click);
                    seg_actions.insert(A11yAction::Focus);
                    ui.declare_semantics(
                        seg_key,
                        SemanticIntent::new(Role::Button, (*segment).to_owned())
                            .with_focusable(true)
                            .with_actions(seg_actions),
                    );

                    let mut seg_desc = RawNodeDesc::container()
                        .row()
                        .align(unbound_abi::Align::Center)
                        .padding(unbound_abi::Edges::ltrb(4.0, 2.0, 4.0, 2.0))
                        .radius(unbound_theme::CornerRole::Control.base_radius())
                        .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE);
                    seg_desc.flex_shrink = 0.0;
                    if is_pressed {
                        seg_desc =
                            seg_desc.fill_token(u32::from(unbound_theme::Token::PRESSED.raw()));
                    }
                    let text_token = if is_hovered || is_pressed {
                        unbound_theme::Token::TEXT_PRIMARY
                    } else {
                        unbound_theme::Token::TEXT_SECONDARY
                    };
                    ui.container(seg_key, seg_desc, |btn| {
                        let mut style = TextStyle::sized(title_size);
                        style.weight = semibold;
                        btn.text_inline(mix_key(seg_key, 0x1), *segment, style, text_token);
                    });

                    ui.shell_icon(
                        mix_key(raw_key, 0xb2ea_5e90 ^ (idx as u64)),
                        unbound_widgets::ShellIconDesc::new(
                            unbound_icons::FluentIcon::ChevronRight,
                        )
                        .size(16.0)
                        .color(unbound_theme::Token::TEXT_SECONDARY),
                    );
                }
            }
        })
    }

    pub fn win11_nav_sidebar_item(
        &mut self,
        key: impl KeyDiscriminator,
        icon: impl Into<unbound_widgets::WidgetIcon>,
        label: &str,
        selected: bool,
    ) -> NodeId {
        self.win11_nav_sidebar_item_with_trailing(key, icon, label, selected, |_| {})
    }

    pub fn win11_nav_sidebar_item_with_trailing(
        &mut self,
        key: impl KeyDiscriminator,
        icon: impl Into<unbound_widgets::WidgetIcon>,
        label: &str,
        selected: bool,
        build_trailing: impl FnOnce(&mut Self),
    ) -> NodeId {
        let icon = icon.into();
        let raw_key = key.into_u64();
        let effective_key = if !self.key_scope.is_root() && raw_key != 0 {
            self.key_scope.key(raw_key)
        } else {
            raw_key
        };
        let is_hovered = self.ctx.is_hovered(effective_key);
        let is_pressed = self.ctx.is_pressed(effective_key);

        let mut tab_actions = A11yActions::single(A11yAction::Click);
        tab_actions.insert(A11yAction::Focus);
        let nav_intent = SemanticIntent::new(Role::Tab, label.to_owned())
            .with_selected(selected)
            .with_focusable(true)
            .with_actions(tab_actions);

        let mut item_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .height(Dim::px(36.0))
            .align(unbound_abi::Align::Center)
            .padding(unbound_abi::Edges::ltrb(0.0, 0.0, 12.0, 0.0))
            .gap(9.0)
            .radius(unbound_theme::CornerRole::Nav.base_radius())
            .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE | NodeFlags::CLIP)
            .receive_ancestor_hover();
        item_desc.min_width = Dim::px(0.0);
        item_desc.flex_shrink = 0.0;

        if selected {
            item_desc = item_desc.fill_token(u32::from(unbound_theme::Token::NAV_SELECTED.raw()));
        } else if is_pressed {
            item_desc = item_desc.fill_token(u32::from(unbound_theme::Token::PRESSED.raw()));
        } else if is_hovered {
            item_desc = item_desc.fill_token(u32::from(unbound_theme::Token::NAV_HOVER.raw()));
        }

        let label_slot_key = mix_key(raw_key, 0x51de_1ab1);
        let font_size = unbound_theme::typography::font_size::BODY;
        let font_weight = if selected {
            unbound_theme::typography::weight::SEMIBOLD
        } else {
            unbound_theme::typography::weight::REGULAR
        };
        let display_label = self.elide_for_slot(label_slot_key, label, font_size, font_weight);

        self.container_semantic(raw_key, item_desc, nav_intent, |ui| {
            let mut pill_desc = RawNodeDesc::container()
                .width(Dim::px(
                    unbound_theme::typography::geometry::NAV_INDICATOR_WIDTH,
                ))
                .height(Dim::px(16.0))
                .radius(1.5);
            pill_desc.flex_shrink = 0.0;
            if selected {
                pill_desc = pill_desc.fill_token(u32::from(unbound_theme::Token::PRIMARY.raw()));
            }
            ui.container(mix_key(raw_key, 0x51de_9111), pill_desc, |_| {});

            let mut content_desc = RawNodeDesc::container()
                .row()
                .align(unbound_abi::Align::Center)
                .gap(unbound_theme::typography::geometry::NAV_ICON_GAP)
                .flags(NodeFlags::CLIP);
            content_desc.min_width = Dim::px(0.0);
            content_desc.flex_grow = 1.0;
            content_desc.flex_basis = Dim::px(0.0);

            ui.container(mix_key(raw_key, 0x51de_c017), content_desc, |row| {
                if !matches!(icon, unbound_widgets::WidgetIcon::None) {
                    row.add(
                        mix_key(raw_key, 0x51de_1c01),
                        NavSidebarIconWidget {
                            icon: icon.clone(),
                            size: unbound_theme::typography::geometry::SETTINGS_NAV_ICON_SIZE,
                            color: unbound_theme::Token::TEXT_PRIMARY,
                            z: 690,
                        },
                    );
                }

                let mut text_slot = RawNodeDesc::container()
                    .row()
                    .align(unbound_abi::Align::Center)
                    .flags(NodeFlags::CLIP);
                text_slot.min_width = Dim::px(0.0);
                text_slot.flex_grow = 1.0;
                text_slot.flex_basis = Dim::px(0.0);

                row.container(label_slot_key, text_slot, |slot| {
                    let mut style = TextStyle::sized(font_size);
                    style.weight = font_weight;
                    slot.text_inline(
                        mix_key(raw_key, 0x51de_7e47),
                        display_label,
                        style,
                        unbound_theme::Token::TEXT_PRIMARY,
                    );
                });
            });

            build_trailing(ui);
        })
    }

    pub fn win11_drill_in_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon: Option<unbound_icons::FluentIcon>,
        title: &str,
        subtitle: &str,
        trailing_hint: Option<&str>,
    ) -> NodeId {
        let raw_key = key.into_u64();
        let effective_key = if !self.key_scope.is_root() && raw_key != 0 {
            self.key_scope.key(raw_key)
        } else {
            raw_key
        };
        let is_hovered = self.ctx.is_hovered(effective_key);
        let is_pressed = self.ctx.is_pressed(effective_key);

        let mut card_actions = A11yActions::single(A11yAction::Click);
        card_actions.insert(A11yAction::Focus);
        let mut intent = SemanticIntent::new(Role::Button, title.to_owned())
            .with_focusable(true)
            .with_actions(card_actions);
        if !subtitle.is_empty() {
            intent = intent.with_description(subtitle.to_owned());
        }

        let bg_token = if is_pressed {
            unbound_theme::Token::CARD_BG_PRESSED
        } else if is_hovered {
            unbound_theme::Token::CARD_BG_HOVER
        } else {
            unbound_theme::Token::CARD_BG
        };
        let border_token = if is_hovered || is_pressed {
            unbound_theme::Token::CARD_BORDER_HOVER
        } else {
            unbound_theme::Token::CARD_BORDER
        };

        let mut card_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(unbound_abi::Align::Center)
            .padding(unbound_abi::Edges::ltrb(16.0, 12.0, 16.0, 12.0))
            .gap(16.0)
            .radius(unbound_theme::CornerRole::Card.base_radius())
            .fill_token(u32::from(bg_token.raw()))
            .border(u32::from(border_token.raw()), 1.0)
            .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE | NodeFlags::CLIP)
            .receive_ancestor_hover();
        card_desc.min_width = Dim::px(0.0);
        card_desc.min_height = Dim::px(48.0);
        card_desc.flex_shrink = 0.0;

        let text_col_key = mix_key(raw_key, 0xd211_7e47);
        let title_size = unbound_theme::typography::font_size::BODY;
        let title_weight = unbound_theme::typography::weight::SEMIBOLD;
        let subtitle_size = unbound_theme::typography::font_size::CAPTION;
        let subtitle_weight = unbound_theme::typography::weight::REGULAR;
        let display_title = self.elide_for_slot(text_col_key, title, title_size, title_weight);
        let display_subtitle =
            self.elide_for_slot(text_col_key, subtitle, subtitle_size, subtitle_weight);

        self.container_semantic(raw_key, card_desc, intent, |ui| {
            if let Some(ic) = icon {
                ui.shell_icon(
                    mix_key(raw_key, 0xd211_1c01),
                    unbound_widgets::ShellIconDesc::new(ic)
                        .size(unbound_theme::typography::geometry::SETTINGS_ROW_ICON_SIZE)
                        .color(unbound_theme::Token::TEXT_PRIMARY),
                );
            }

            let mut text_col = RawNodeDesc::container()
                .column()
                .gap(2.0)
                .flags(NodeFlags::CLIP);
            text_col.min_width = Dim::px(0.0);
            text_col.min_height = Dim::px(0.0);
            text_col.flex_grow = 1.0;
            text_col.flex_basis = Dim::px(0.0);

            ui.container(text_col_key, text_col, |col| {
                col.text_primary(
                    mix_key(raw_key, 0xd211_7171),
                    display_title,
                    title_size,
                    title_weight,
                );
                if !subtitle.is_empty() {
                    col.text_muted(
                        mix_key(raw_key, 0xd211_50b7),
                        display_subtitle,
                        subtitle_size,
                    );
                }
            });

            ui.row_center(mix_key(raw_key, 0xd211_72a1), 8.0, |right| {
                if let Some(hint) = trailing_hint {
                    if !hint.is_empty() {
                        right.text_muted(
                            mix_key(raw_key, 0xd211_4117),
                            hint,
                            unbound_theme::typography::font_size::CAPTION,
                        );
                    }
                }
                right.shell_icon(
                    mix_key(raw_key, 0xd211_c4e7),
                    unbound_widgets::ShellIconDesc::new(unbound_icons::FluentIcon::ChevronRight)
                        .size(12.0)
                        .color(unbound_theme::Token::TEXT_SECONDARY),
                );
            });
        })
    }

    #[track_caller]
    pub fn row_start(&mut self, key: u64, gap: f32, build: impl FnOnce(&mut Self)) -> NodeId {
        let mut desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(unbound_abi::Align::Center)
            .justify(unbound_abi::Justify::FlexStart)
            .gap(gap);
        desc.min_width = Dim::px(0.0);
        desc.flex_shrink = 0.0;
        self.container(key, desc, build)
    }

    #[track_caller]
    pub fn row_start_grow(&mut self, key: u64, gap: f32, build: impl FnOnce(&mut Self)) -> NodeId {
        let mut desc = RawNodeDesc::container()
            .row()
            .align(unbound_abi::Align::Center)
            .justify(unbound_abi::Justify::FlexStart)
            .gap(gap);
        desc.min_width = Dim::px(0.0);
        desc.flex_grow = 1.0;
        desc.flex_shrink = 1.0;
        desc.flex_basis = Dim::px(0.0);
        self.container(key, desc, build)
    }

    #[track_caller]
    pub fn row_center(&mut self, key: u64, gap: f32, build: impl FnOnce(&mut Self)) -> NodeId {
        let mut desc = RawNodeDesc::container()
            .row()
            .align(unbound_abi::Align::Center)
            .gap(gap);
        desc.flex_shrink = 0.0;
        self.container(key, desc, build)
    }

    #[track_caller]
    pub fn row_wrap(&mut self, key: u64, gap: f32, build: impl FnOnce(&mut Self)) -> NodeId {
        let mut desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(unbound_abi::Align::Center)
            .gap(gap)
            .flags(NodeFlags::WRAP);
        desc.flex_shrink = 0.0;
        self.container(key, desc, build)
    }

    #[track_caller]
    pub fn col_stretch(&mut self, key: u64, gap: f32, build: impl FnOnce(&mut Self)) -> NodeId {
        let mut desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .gap(gap);
        desc.flex_shrink = 0.0;
        self.container(key, desc, build)
    }

    #[track_caller]
    pub fn col_grow(&mut self, key: u64, gap: f32, build: impl FnOnce(&mut Self)) -> NodeId {
        let mut desc = RawNodeDesc::container().column().gap(gap);
        desc.min_width = Dim::px(0.0);
        desc.min_height = Dim::px(0.0);
        desc.flex_grow = 1.0;
        desc.flex_basis = Dim::px(0.0);
        self.container(key, desc, build)
    }

    pub fn split_pane(
        &mut self,
        key: u64,
        vertical: bool,
        first: impl FnOnce(&mut Self),
        second: impl FnOnce(&mut Self),
    ) -> NodeId {
        let pane = if vertical {
            unbound_widgets::SplitPane::vertical()
        } else {
            unbound_widgets::SplitPane::horizontal()
        };
        self.split_pane_with(key, pane, first, second)
    }

    fn build_split_pane_outer_desc(desc: &unbound_widgets::SplitPaneDesc) -> RawNodeDesc {
        let outer_desc = if desc.is_horizontal() {
            RawNodeDesc::container().row()
        } else {
            RawNodeDesc::container().column()
        };
        if desc.rect.width() > 0.0 && desc.rect.height() > 0.0 {
            outer_desc.size(desc.rect.width(), desc.rect.height())
        } else {
            outer_desc
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
        }
    }

    fn resolve_split_pane_state(
        &self,
        key: u64,
        split_pane: &unbound_widgets::SplitPane,
    ) -> (u64, unbound_widgets::SplitPaneDesc, f32) {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        let prev_rect = self
            .widget_rect(effective_key)
            .filter(|r| r.width() > 0.0 && r.height() > 0.0)
            .unwrap_or_else(|| {
                if split_pane.desc.rect.width() > 0.0 && split_pane.desc.rect.height() > 0.0 {
                    split_pane.desc.rect
                } else {
                    self.viewport_rect()
                }
            });

        let mut clamped_desc = split_pane.desc.clone();
        clamped_desc.rect = prev_rect;
        let ratio = {
            let mut store = self.widget_state.borrow_mut();
            let is_new = store
                .get::<unbound_widgets::SplitPaneState>(effective_key)
                .is_none();
            let state = store.entry::<unbound_widgets::SplitPaneState>(effective_key);
            if is_new {
                *state = unbound_widgets::SplitPaneState::new(
                    clamped_desc.clamp_ratio(split_pane.initial_ratio),
                );
            } else if !state.dragging {
                state.sync_controlled_ratio(&clamped_desc, split_pane.initial_ratio);
            }
            state.effective_ratio(&clamped_desc)
        };
        (effective_key, clamped_desc, ratio)
    }

    #[track_caller]
    pub fn split_pane_with(
        &mut self,
        key: u64,
        split_pane: unbound_widgets::SplitPane,
        first: impl FnOnce(&mut Self),
        second: impl FnOnce(&mut Self),
    ) -> NodeId {
        let (effective_key, _clamped_desc, ratio) = self.resolve_split_pane_state(key, &split_pane);
        let is_horizontal = split_pane.desc.is_horizontal();
        let handle_size = split_pane.desc.handle_size;
        let outer_desc = Self::build_split_pane_outer_desc(&split_pane.desc);
        let node = self.container(key, outer_desc, |ui| {
            let mut first_desc = RawNodeDesc::container().flags(NodeFlags::CLIP);
            first_desc.min_width = Dim::px(0.0);
            first_desc.min_height = Dim::px(0.0);
            first_desc.flex_grow = ratio.max(0.0);
            first_desc.flex_shrink = 1.0;
            first_desc.flex_basis = Dim::px(0.0);
            ui.container(key ^ 0x5350_4C54_5F31u64, first_desc, first);

            let mut spacer_desc = RawNodeDesc::container();
            spacer_desc.flex_shrink = 0.0;
            if is_horizontal {
                spacer_desc = spacer_desc.width(Dim::px(handle_size));
            } else {
                spacer_desc = spacer_desc.height(Dim::px(handle_size));
            }
            ui.container(key ^ 0x5350_4C54_5F47u64, spacer_desc, |_| {});

            let mut second_desc = RawNodeDesc::container().flags(NodeFlags::CLIP);
            second_desc.min_width = Dim::px(0.0);
            second_desc.min_height = Dim::px(0.0);
            second_desc.flex_grow = (1.0_f32 - ratio).max(0.0);
            second_desc.flex_shrink = 1.0;
            second_desc.flex_basis = Dim::px(0.0);
            ui.container(key ^ 0x5350_4C54_5F32u64, second_desc, second);
        });

        self.pending.push(PendingWidget {
            key: effective_key,
            node,
            spec: WidgetSpec::UiWidget(Arc::new(split_pane)),
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        node
    }

    #[track_caller]
    #[expect(clippy::too_many_arguments)]
    pub fn collapsible_split_pane(
        &mut self,
        key: u64,
        split_pane: unbound_widgets::SplitPane,
        side: unbound_widgets::SplitSide,
        open: bool,
        options: CollapsiblePaneOptions,
        first: impl FnOnce(&mut Self),
        second: impl FnOnce(&mut Self),
    ) -> NodeId {
        let (effective_key, clamped_desc, ratio) = self.resolve_split_pane_state(key, &split_pane);
        let orientation = if split_pane.desc.is_horizontal() {
            unbound_workspace::SplitOrientation::Horizontal
        } else {
            unbound_workspace::SplitOrientation::Vertical
        };
        let suppression = if self.transition_scope.is_in_layout_transition() {
            unbound_anim::PresenceSuppressionReason::PARENT_TRANSITION_ACTIVE
        } else {
            unbound_anim::PresenceSuppressionReason::NONE
        };
        let (animator, is_animating, incoming_opacity, immediate_cb) = {
            let mut store = self.widget_state.borrow_mut();
            let st = store.use_state_or_init::<CollapsiblePaneRuntimeState>(
                effective_key,
                CollapsiblePaneRuntimeState::default,
            );
            let cb = st.sync_declarative_split(
                open,
                Some(orientation),
                &options,
                self.ctx.motion_policy,
                suppression,
                clamped_desc.rect,
            );
            (
                *st.animator(),
                st.is_transitioning(),
                st.orientation_fade().incoming_opacity(),
                cb,
            )
        };
        if let Some((settled_open, cb)) = immediate_cb {
            cb(settled_open);
        }
        {
            let slot_key = match side {
                unbound_widgets::SplitSide::First => collapsible_split_first_key(key),
                unbound_widgets::SplitSide::Second => collapsible_split_second_key(key),
            };
            let mut anims = self.active_content_animations.borrow_mut();
            if is_animating && !anims.collapsible_panes.contains(&effective_key) {
                anims.collapsible_panes.push(effective_key);
            }
            if is_animating {
                anims.has_continuous = true;
            }
            anims.collapsible_split_snapshots.push((
                effective_key,
                slot_key,
                clamped_desc.rect,
                self.z_base,
            ));
        }

        let is_horizontal = split_pane.desc.is_horizontal();
        let outer_desc = Self::build_split_pane_outer_desc(&split_pane.desc);
        let config =
            CollapsibleSplitConfig::new(side).with_collapsed_extent(options.collapsed_extent);
        let geom = compute_collapsible_split_geometry(&clamped_desc, ratio, &animator, config);
        let broadcast_active = is_animating || geom.transitioning;

        if !geom.mount_collapsible {
            return self.with_transition_scope(effective_key, broadcast_active, |ui| {
                ui.container_with_opacity(key, outer_desc, incoming_opacity, |inner_ui| {
                    let mut main_desc = RawNodeDesc::container().flags(NodeFlags::CLIP);
                    main_desc.min_width = Dim::px(0.0);
                    main_desc.min_height = Dim::px(0.0);
                    main_desc.flex_grow = 1.0;
                    main_desc.flex_shrink = 1.0;
                    main_desc.flex_basis = Dim::px(0.0);
                    match side {
                        unbound_widgets::SplitSide::First => {
                            inner_ui.container(
                                collapsible_split_second_key(key),
                                main_desc,
                                second,
                            );
                        }
                        unbound_widgets::SplitSide::Second => {
                            inner_ui.container(collapsible_split_first_key(key), main_desc, first);
                        }
                    }
                })
            });
        }

        if !geom.transitioning && geom.progress >= 1.0 - 1e-5 {
            return self.with_transition_scope(effective_key, broadcast_active, |ui| {
                if (incoming_opacity - 1.0).abs() > 1e-4 {
                    ui.container_with_opacity(key, outer_desc, incoming_opacity, |inner_ui| {
                        inner_ui.split_pane_with(key, split_pane, first, second);
                    })
                } else {
                    ui.split_pane_with(key, split_pane, first, second)
                }
            });
        }

        let handle_size = split_pane.desc.handle_size;
        let build_collapsible_slot =
            |ui: &mut Self, slot_key: u64, content: Box<dyn FnOnce(&mut Self) + '_>| {
                let mut slot_desc = RawNodeDesc::container().flags(NodeFlags::CLIP);
                slot_desc.min_width = Dim::px(0.0);
                slot_desc.min_height = Dim::px(0.0);
                slot_desc.flex_grow = 0.0;
                slot_desc.flex_shrink = 0.0;
                if is_horizontal {
                    slot_desc = slot_desc
                        .width(Dim::px(geom.slot_extent))
                        .height(Dim::percent(100.0));
                } else {
                    slot_desc = slot_desc
                        .width(Dim::percent(100.0))
                        .height(Dim::px(geom.slot_extent));
                }
                ui.container(slot_key, slot_desc, |slot_ui| {
                    let mut inner_desc = RawNodeDesc::container();
                    inner_desc.flex_shrink = 0.0;
                    if is_horizontal {
                        inner_desc = inner_desc
                            .width(Dim::px(geom.target_extent))
                            .height(Dim::percent(100.0))
                            .transform([1.0, 0.0, 0.0, 1.0, geom.inner_axial_offset, 0.0]);
                        inner_desc.min_width = Dim::px(geom.target_extent);
                    } else {
                        inner_desc = inner_desc
                            .width(Dim::percent(100.0))
                            .height(Dim::px(geom.target_extent))
                            .transform([1.0, 0.0, 0.0, 1.0, 0.0, geom.inner_axial_offset]);
                        inner_desc.min_height = Dim::px(geom.target_extent);
                    }
                    slot_ui.container_with_opacity(
                        collapsible_split_inner_key(key),
                        inner_desc,
                        (geom.pane_opacity * incoming_opacity).clamp(0.0, 1.0),
                        content,
                    );
                });
            };

        let node = self.with_transition_scope(effective_key, broadcast_active, |outer_ui| {
            outer_ui.container(key, outer_desc, |ui| {
                let mut spacer_desc = RawNodeDesc::container();
                spacer_desc.flex_shrink = 0.0;
                if is_horizontal {
                    spacer_desc = spacer_desc.width(Dim::px(handle_size));
                } else {
                    spacer_desc = spacer_desc.height(Dim::px(handle_size));
                }

                let mut main_desc = RawNodeDesc::container().flags(NodeFlags::CLIP);
                main_desc.min_width = Dim::px(0.0);
                main_desc.min_height = Dim::px(0.0);
                main_desc.flex_grow = 1.0;
                main_desc.flex_shrink = 1.0;
                main_desc.flex_basis = Dim::px(0.0);

                match side {
                    unbound_widgets::SplitSide::First => {
                        build_collapsible_slot(
                            ui,
                            collapsible_split_first_key(key),
                            Box::new(first),
                        );
                        ui.container(collapsible_split_spacer_key(key), spacer_desc, |_| {});
                        ui.container(collapsible_split_second_key(key), main_desc, second);
                    }
                    unbound_widgets::SplitSide::Second => {
                        ui.container(collapsible_split_first_key(key), main_desc, first);
                        ui.container(collapsible_split_spacer_key(key), spacer_desc, |_| {});
                        build_collapsible_slot(
                            ui,
                            collapsible_split_second_key(key),
                            Box::new(second),
                        );
                    }
                }
            })
        });

        self.pending.push(PendingWidget {
            key: effective_key,
            node,
            spec: WidgetSpec::UiWidget(Arc::new(split_pane.with_gutter_rect(geom.gutter_rect))),
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        node
    }

    #[track_caller]
    pub fn dynamic_split_panes<'b>(
        &mut self,
        key: u64,
        config: DynamicSplitPanesConfig,
        panes: Vec<DynamicSplitPaneEntry<'b>>,
    ) -> NodeId {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        let policy = self.ctx.motion_policy;
        let suppression = if self.transition_scope.is_in_layout_transition() {
            unbound_anim::PresenceSuppressionReason::PARENT_TRANSITION_ACTIVE
        } else {
            unbound_anim::PresenceSuppressionReason::NONE
        };
        let pane_meta: Vec<(u64, unbound_anim::GhostPolicy)> = panes
            .iter()
            .map(|p| (p.key, p.resolve_ghost_policy(config.ghost_policy)))
            .collect();
        let (sync_outcome, pane_opacities) = {
            let mut store = self.widget_state.borrow_mut();
            let st = store.use_state_or_init::<DynamicSplitPanesRuntimeState>(
                effective_key,
                DynamicSplitPanesRuntimeState::new,
            );
            let outcome = st.sync_panes(&pane_meta, &config, policy, suppression);
            let ops: Vec<f32> = panes
                .iter()
                .map(|p| st.pane_enter_opacity(p.key, policy))
                .collect();
            (outcome, ops)
        };
        {
            let mut anims = self.active_content_animations.borrow_mut();
            if sync_outcome.is_transitioning && !anims.dynamic_split_panes.contains(&effective_key)
            {
                anims.dynamic_split_panes.push(effective_key);
            }
            if sync_outcome.is_transitioning {
                anims.has_continuous = true;
            }
            anims
                .dynamic_split_snapshots
                .push(DynamicSplitSnapshotEntry {
                    effective_key,
                    container_key: key,
                    container_policy: config.ghost_policy,
                    pane_meta,
                    z_base: self.z_base,
                });
        }

        let is_horizontal = matches!(
            config.orientation,
            unbound_workspace::SplitOrientation::Horizontal
        );
        let mut outer_desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        outer_desc = if is_horizontal {
            outer_desc.row()
        } else {
            outer_desc.column()
        };

        let pane_count = panes.len();
        let handle_size = config.handle_size;
        self.with_transition_scope(effective_key, sync_outcome.is_transitioning, |outer_ui| {
            outer_ui.container(key, outer_desc, |ui| {
                for (idx, (entry, opacity)) in panes.into_iter().zip(pane_opacities).enumerate() {
                    let mut pane_desc = RawNodeDesc::container().flags(NodeFlags::CLIP);
                    pane_desc.min_width = if is_horizontal {
                        Dim::px(entry.min_extent)
                    } else {
                        Dim::px(0.0)
                    };
                    pane_desc.min_height = if is_horizontal {
                        Dim::px(0.0)
                    } else {
                        Dim::px(entry.min_extent)
                    };
                    pane_desc.flex_grow = entry.weight;
                    pane_desc.flex_shrink = 1.0;
                    pane_desc.flex_basis = Dim::px(0.0);
                    if is_horizontal {
                        pane_desc = pane_desc.height(Dim::percent(100.0));
                    } else {
                        pane_desc = pane_desc.width(Dim::percent(100.0));
                    }
                    ui.container_with_opacity(entry.key, pane_desc, opacity, |pane_ui| {
                        (entry.build)(pane_ui);
                    });
                    if idx + 1 < pane_count && handle_size > 0.0 {
                        let mut sep_desc = RawNodeDesc::container();
                        sep_desc.flex_shrink = 0.0;
                        if is_horizontal {
                            sep_desc = sep_desc
                                .width(Dim::px(handle_size))
                                .height(Dim::percent(100.0));
                        } else {
                            sep_desc = sep_desc
                                .width(Dim::percent(100.0))
                                .height(Dim::px(handle_size));
                        }
                        let sep_key = key ^ 0x4459_4E5F_5350u64 ^ ((idx as u64) + 1);
                        ui.container(sep_key, sep_desc, |_| {});
                    }
                }
            })
        })
    }

    #[track_caller]
    #[expect(clippy::too_many_arguments)]
    pub fn collapsible_side_pane(
        &mut self,
        key: u64,
        side: unbound_widgets::DrawerSide,
        open: bool,
        target_extent: f32,
        mode: CollapsiblePaneMode,
        options: CollapsiblePaneOptions,
        content: impl FnOnce(&mut Self),
    ) -> NodeId {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        let policy = self.ctx.motion_policy;
        let ghost_policy = options.effective_ghost_policy();
        let presence_opts = unbound_anim::PresenceMotionOptions::new(
            unbound_anim::MotionToken::OverlayEnter,
            unbound_anim::MotionToken::OverlayExit,
            unbound_anim::MotionCategory::Movement,
            unbound_anim::MotionCategory::SurfaceFade,
            ghost_policy,
        );
        let suppression = if self.transition_scope.is_in_layout_transition() {
            unbound_anim::PresenceSuppressionReason::PARENT_TRANSITION_ACTIVE
        } else {
            unbound_anim::PresenceSuppressionReason::NONE
        };
        let (sample, is_animating, immediate_cb) = {
            let mut store = self.widget_state.borrow_mut();
            let st = store.use_state_or_init::<PresenceRuntimeState>(effective_key, || {
                PresenceRuntimeState::new(open, presence_opts)
            });
            let cb = st.sync_declarative(
                open,
                presence_opts,
                options.appear_on_mount,
                policy,
                suppression,
                options.on_settled.clone(),
            );
            (st.sample(policy), st.is_transitioning(), cb)
        };
        if let Some((settled_open, cb)) = immediate_cb {
            cb(settled_open);
        }
        if is_animating {
            let mut anims = self.active_content_animations.borrow_mut();
            if !anims.presence_motions.contains(&effective_key) {
                anims.presence_motions.push(effective_key);
            }
            anims.has_continuous = true;
        }

        let target_extent = if target_extent.is_finite() && target_extent > 0.0 {
            target_extent
        } else {
            0.0
        };
        let collapsed_extent =
            if options.collapsed_extent.is_finite() && options.collapsed_extent > 0.0 {
                options.collapsed_extent.min(target_extent)
            } else {
                0.0
            };
        let has_compact_collapsed = collapsed_extent > 0.0;
        let mount_content = has_compact_collapsed || open;
        let is_horizontal = matches!(
            side,
            unbound_widgets::DrawerSide::Left | unbound_widgets::DrawerSide::Right
        );

        if !mount_content {
            let mut empty_desc = RawNodeDesc::container().flags(NodeFlags::CLIP);
            empty_desc.flex_grow = 0.0;
            empty_desc.flex_shrink = 0.0;
            if mode == CollapsiblePaneMode::Overlay {
                empty_desc = empty_desc.absolute().size(0.0, 0.0);
            } else if is_horizontal {
                empty_desc = empty_desc.width(Dim::px(0.0)).height(Dim::percent(100.0));
            } else {
                empty_desc = empty_desc.width(Dim::percent(100.0)).height(Dim::px(0.0));
            }
            return self.container(key, empty_desc, |_| {});
        }

        let progress = sample.movement_progress.clamp(0.0, 1.0);
        let slot_extent = (collapsed_extent + (target_extent - collapsed_extent) * progress)
            .clamp(collapsed_extent, target_extent);
        let inner_axial_offset = if !is_animating || has_compact_collapsed {
            0.0
        } else {
            match side {
                unbound_widgets::DrawerSide::Left | unbound_widgets::DrawerSide::Top => {
                    -(target_extent - slot_extent)
                }
                unbound_widgets::DrawerSide::Right | unbound_widgets::DrawerSide::Bottom => 0.0,
            }
        };
        let pane_opacity = if !is_animating || has_compact_collapsed {
            1.0
        } else {
            (0.65 + 0.35 * sample.opacity).clamp(0.0, 1.0)
        };

        let mut slot_desc = RawNodeDesc::container().flags(NodeFlags::CLIP);
        slot_desc.min_width = Dim::px(0.0);
        slot_desc.min_height = Dim::px(0.0);
        slot_desc.flex_grow = 0.0;
        slot_desc.flex_shrink = 0.0;
        if is_horizontal {
            slot_desc = slot_desc
                .width(Dim::px(slot_extent))
                .height(Dim::percent(100.0));
        } else {
            slot_desc = slot_desc
                .width(Dim::percent(100.0))
                .height(Dim::px(slot_extent));
        }

        let mut inner_desc = RawNodeDesc::container();
        inner_desc.flex_shrink = 0.0;
        if is_horizontal {
            inner_desc = inner_desc
                .width(Dim::px(target_extent))
                .height(Dim::percent(100.0))
                .transform([1.0, 0.0, 0.0, 1.0, inner_axial_offset, 0.0]);
            inner_desc.min_width = Dim::px(target_extent);
        } else {
            inner_desc = inner_desc
                .width(Dim::percent(100.0))
                .height(Dim::px(target_extent))
                .transform([1.0, 0.0, 0.0, 1.0, 0.0, inner_axial_offset]);
            inner_desc.min_height = Dim::px(target_extent);
        }

        self.with_transition_scope(effective_key, is_animating, |outer_ui| match mode {
            CollapsiblePaneMode::Push => outer_ui.container(key, slot_desc, |slot_ui| {
                slot_ui.container_with_opacity(
                    collapsible_side_pane_inner_key(key),
                    inner_desc,
                    pane_opacity,
                    content,
                );
            }),
            CollapsiblePaneMode::Overlay => {
                let justify = match side {
                    unbound_widgets::DrawerSide::Left | unbound_widgets::DrawerSide::Top => {
                        unbound_abi::Justify::FlexStart
                    }
                    unbound_widgets::DrawerSide::Right | unbound_widgets::DrawerSide::Bottom => {
                        unbound_abi::Justify::FlexEnd
                    }
                };
                let mut wrapper_desc = RawNodeDesc::container()
                    .absolute()
                    .width(Dim::percent(100.0))
                    .height(Dim::percent(100.0))
                    .justify(justify);
                wrapper_desc = if is_horizontal {
                    wrapper_desc.row()
                } else {
                    wrapper_desc.column()
                };
                outer_ui.container(key, wrapper_desc, |wrap_ui| {
                    wrap_ui.container(collapsible_side_pane_slot_key(key), slot_desc, |slot_ui| {
                        slot_ui.container_with_opacity(
                            collapsible_side_pane_inner_key(key),
                            inner_desc,
                            pane_opacity,
                            content,
                        );
                    });
                })
            }
        })
    }

    #[track_caller]
    pub fn drawer(
        &mut self,
        key: u64,
        side: unbound_widgets::DrawerSide,
        size: f32,
        open: bool,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        let (openness, is_animating) = {
            let mut store = self.widget_state.borrow_mut();
            let st = store.use_state_or_init::<unbound_widgets::DrawerState>(effective_key, || {
                unbound_widgets::DrawerState::new(open)
            });
            st.set_open(open);
            if st.is_animating()
                && self
                    .ctx
                    .motion_policy
                    .should_snap_for(unbound_anim::MotionCategory::Movement, false)
            {
                st.snap_to(open);
            }
            (st.openness(), st.is_animating())
        };
        if is_animating {
            let mut anims = self.active_content_animations.borrow_mut();
            if !anims.drawers.contains(&effective_key) {
                anims.drawers.push(effective_key);
            }
            anims.has_continuous = true;
        }

        let target_extent = if size.is_finite() && size > 0.0 {
            size
        } else {
            0.0
        };
        let slot_extent = (target_extent * openness).clamp(0.0, target_extent);
        let is_horizontal = matches!(
            side,
            unbound_widgets::DrawerSide::Left | unbound_widgets::DrawerSide::Right
        );

        if openness <= 0.001 && !is_animating {
            let empty_desc = RawNodeDesc::container()
                .absolute()
                .size(0.0, 0.0)
                .flags(NodeFlags::CLIP);
            return self.container(key, empty_desc, |_| {});
        }

        let justify = match side {
            unbound_widgets::DrawerSide::Left | unbound_widgets::DrawerSide::Top => {
                unbound_abi::Justify::FlexStart
            }
            unbound_widgets::DrawerSide::Right | unbound_widgets::DrawerSide::Bottom => {
                unbound_abi::Justify::FlexEnd
            }
        };
        let mut wrapper_desc = RawNodeDesc::container()
            .absolute()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .justify(justify);
        wrapper_desc = if is_horizontal {
            wrapper_desc.row()
        } else {
            wrapper_desc.column()
        };

        let mut slot_desc = RawNodeDesc::container().flags(NodeFlags::CLIP);
        slot_desc.min_width = Dim::px(0.0);
        slot_desc.min_height = Dim::px(0.0);
        slot_desc.flex_grow = 0.0;
        slot_desc.flex_shrink = 0.0;
        if is_horizontal {
            slot_desc = slot_desc
                .width(Dim::px(slot_extent))
                .height(Dim::percent(100.0));
        } else {
            slot_desc = slot_desc
                .width(Dim::percent(100.0))
                .height(Dim::px(slot_extent));
        }

        let inner_offset = match side {
            unbound_widgets::DrawerSide::Left | unbound_widgets::DrawerSide::Top => {
                -(target_extent - slot_extent)
            }
            unbound_widgets::DrawerSide::Right | unbound_widgets::DrawerSide::Bottom => 0.0,
        };
        let mut inner_desc = RawNodeDesc::container();
        inner_desc.flex_shrink = 0.0;
        if is_horizontal {
            inner_desc = inner_desc
                .width(Dim::px(target_extent))
                .height(Dim::percent(100.0))
                .transform([1.0, 0.0, 0.0, 1.0, inner_offset, 0.0]);
            inner_desc.min_width = Dim::px(target_extent);
        } else {
            inner_desc = inner_desc
                .width(Dim::percent(100.0))
                .height(Dim::px(target_extent))
                .transform([1.0, 0.0, 0.0, 1.0, 0.0, inner_offset]);
            inner_desc.min_height = Dim::px(target_extent);
        }

        self.container(key, wrapper_desc, |wrap_ui| {
            wrap_ui.container(collapsible_side_pane_slot_key(key), slot_desc, |slot_ui| {
                slot_ui.container(collapsible_side_pane_inner_key(key), inner_desc, build);
            });
        })
    }

    #[track_caller]
    pub fn text_wrap_colored(
        &mut self,
        key: u64,
        text: impl Into<String>,
        style: TextStyle,
        color: unbound_theme::Token,
    ) -> NodeId {
        let text = text.into();
        let mut desc = RawNodeDesc::container()
            .key(key)
            .width(Dim::percent(100.0))
            .flags(NodeFlags::WRAP);
        desc.min_width = Dim::px(0.0);
        desc.flex_shrink = 1.0;
        let (effective_key, node) = self.reconcile_node(key, desc, core::panic::Location::caller());
        self.world.set_text(node, text.clone());
        let fp = compute_text_measure_fingerprint(&style, true, self.ctx.font_scale());
        self.world.set_measure_fingerprint(node, fp);
        self.pending.push(PendingWidget {
            key: effective_key,
            node,
            spec: WidgetSpec::Text { text, style, color },
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        node
    }

    #[track_caller]
    pub fn text_primary_wrap(
        &mut self,
        key: u64,
        text: impl Into<String>,
        style: TextStyle,
    ) -> NodeId {
        self.text_wrap_colored(key, text, style, unbound_theme::Token::TEXT_PRIMARY)
    }

    #[track_caller]
    pub fn text_muted_wrap(
        &mut self,
        key: u64,
        text: impl Into<String>,
        style: TextStyle,
    ) -> NodeId {
        self.text_wrap_colored(key, text, style, unbound_theme::Token::TEXT_SECONDARY)
    }

    #[track_caller]
    pub fn text_inline(
        &mut self,
        key: u64,
        text: impl Into<String>,
        style: TextStyle,
        color: unbound_theme::Token,
    ) -> NodeId {
        self.text_inline_with_overflow(key, text, style, color, TextOverflow::Clip)
    }

    #[track_caller]
    pub fn text_inline_with_overflow(
        &mut self,
        key: u64,
        text: impl Into<String>,
        style: TextStyle,
        color: unbound_theme::Token,
        overflow: TextOverflow,
    ) -> NodeId {
        let flex_shrink = if overflow == TextOverflow::Ellipsis {
            1.0
        } else {
            0.0
        };
        self.text_inline_with_overflow_shrink(key, text, style, color, overflow, flex_shrink)
    }

    #[track_caller]
    pub fn text_elided(
        &mut self,
        key: u64,
        text: impl Into<String>,
        style: TextStyle,
        color: unbound_theme::Token,
    ) -> NodeId {
        self.text_inline_with_overflow(key, text, style, color, TextOverflow::Ellipsis)
    }

    #[track_caller]
    fn text_inline_with_overflow_shrink(
        &mut self,
        key: u64,
        text: impl Into<String>,
        style: TextStyle,
        color: unbound_theme::Token,
        overflow: TextOverflow,
        flex_shrink: f32,
    ) -> NodeId {
        let text = text.into();
        let mut desc = RawNodeDesc::container().key(key);
        desc.flex_shrink = flex_shrink;
        if overflow == TextOverflow::Ellipsis {
            desc.min_width = Dim::px(0.0);
        }
        let (effective_key, node) = self.reconcile_node(key, desc, core::panic::Location::caller());
        self.world.set_text(node, text.clone());
        let fp = compute_text_measure_fingerprint(&style, false, self.ctx.font_scale());
        self.world.set_measure_fingerprint(node, fp);
        self.pending.push(PendingWidget {
            key: effective_key,
            node,
            spec: WidgetSpec::TextInline {
                text,
                style,
                color,
                overflow,
            },
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        node
    }

    #[track_caller]
    pub fn text_colored(
        &mut self,
        key: u64,
        text: impl Into<String>,
        style: TextStyle,
        color: unbound_theme::Token,
    ) -> NodeId {
        self.text_inline(key, text, style, color)
    }

    #[track_caller]
    pub fn text_primary(
        &mut self,
        key: u64,
        text: impl Into<String>,
        size: f32,
        weight: u16,
    ) -> NodeId {
        let mut style = TextStyle::sized(size);
        style.weight = weight;
        self.text_inline(key, text, style, unbound_theme::Token::TEXT_PRIMARY)
    }

    #[track_caller]
    pub fn text_muted(&mut self, key: u64, text: impl Into<String>, size: f32) -> NodeId {
        let style = TextStyle::sized(size);
        self.text_inline(key, text, style, unbound_theme::Token::TEXT_SECONDARY)
    }

    #[track_caller]
    pub fn text_accent(
        &mut self,
        key: u64,
        text: impl Into<String>,
        size: f32,
        weight: u16,
    ) -> NodeId {
        let mut style = TextStyle::sized(size);
        style.weight = weight;
        self.text_inline(key, text, style, unbound_theme::Token::PRIMARY)
    }

    #[track_caller]
    pub fn text_colored_elided(
        &mut self,
        key: u64,
        text: impl Into<String>,
        style: TextStyle,
        color: unbound_theme::Token,
    ) -> NodeId {
        self.text_elided(key, text, style, color)
    }

    fn has_ancestor_pointer_through(&self) -> bool {
        if self.in_tooltip_overlay {
            return true;
        }
        let mut cur = self.parent;
        while let Some(node_data) = self.world.get(cur) {
            if node_data.desc.has(NodeFlags::POINTER_THROUGH) {
                return true;
            }
            cur = node_data.parent;
        }
        false
    }

    #[track_caller]
    pub fn rich_text_line(
        &mut self,
        key: u64,
        mut desc: unbound_widgets::RichTextLineDesc,
    ) -> NodeId {
        let mut node_desc = RawNodeDesc::container().key(key);
        if self.has_ancestor_pointer_through() {
            desc.selectable = false;
            node_desc = node_desc.flags(NodeFlags::POINTER_THROUGH);
        } else if !desc.selectable {
            node_desc = node_desc.flags(NodeFlags::POINTER_THROUGH);
        }
        if desc.word_wrap {
            node_desc = node_desc.width(Dim::percent(100.0)).flags(NodeFlags::WRAP);
            node_desc.min_width = Dim::px(0.0);
            node_desc.flex_shrink = 1.0;
        } else {
            node_desc.flex_shrink = 0.0;
        }
        if desc.rect.width() > 0.0 {
            node_desc = node_desc.width(Dim::px(desc.rect.width()));
        }
        if desc.rect.height() > 0.0 {
            node_desc = node_desc.height(Dim::px(desc.rect.height()));
        }
        let (effective_key, node) =
            self.reconcile_node(key, node_desc, core::panic::Location::caller());
        self.world.set_text(node, desc.text.clone());
        let fp = compute_rich_text_line_measure_fingerprint(&desc, self.ctx.font_scale());
        self.world.set_measure_fingerprint(node, fp);
        self.pending.push(PendingWidget {
            key: effective_key,
            node,
            spec: WidgetSpec::RichTextLine(desc),
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        node
    }

    #[track_caller]
    pub fn rich_text_spans(
        &mut self,
        key: u64,
        text: impl Into<String>,
        spans: Vec<unbound_text::TextSpan>,
        base_style: TextStyle,
    ) -> NodeId {
        let desc = unbound_widgets::RichTextLineDesc::new(Rect::ZERO, text, spans)
            .with_base_style(base_style);
        self.rich_text_line(key, desc)
    }

    #[track_caller]
    pub fn rich_text_spans_wrapped(
        &mut self,
        key: u64,
        text: impl Into<String>,
        spans: Vec<unbound_text::TextSpan>,
        base_style: TextStyle,
    ) -> NodeId {
        let desc = unbound_widgets::RichTextLineDesc::new(Rect::ZERO, text, spans)
            .with_base_style(base_style)
            .with_word_wrap(true)
            .with_align(unbound_widgets::AlignX::Left, unbound_widgets::AlignY::Top);
        self.rich_text_line(key, desc)
    }

    #[track_caller]
    pub fn rich_text_line_mono(
        &mut self,
        key: u64,
        text: impl Into<String>,
        spans: Vec<unbound_text::TextSpan>,
        font_size: f32,
    ) -> NodeId {
        let desc = unbound_widgets::RichTextLineDesc::new(Rect::ZERO, text, spans)
            .with_base_style(TextStyle::monospace(font_size))
            .with_monospace(true);
        self.rich_text_line(key, desc)
    }

    pub fn collector(&mut self) -> &mut SceneCollector {
        self.collector
    }

    #[must_use]
    pub fn event_sender(&self) -> Option<AppEventSender> {
        self.event_sender.clone()
    }

    pub fn request_png(&mut self, bytes: Vec<u8>) -> unbound_asset::AssetId {
        self.assets.request_png(bytes)
    }

    pub fn upload_external_rgba8(
        &mut self,
        width: u32,
        height: u32,
        srgb: bool,
        rgba: Vec<u8>,
    ) -> ExternalTextureHandle {
        self.assets.upload_external_rgba8(width, height, srgb, rgba)
    }

    pub fn upload_external_rgba8_with_sampler(
        &mut self,
        width: u32,
        height: u32,
        srgb: bool,
        filter: ExternalTextureFilter,
        address_mode: TextureAddressMode,
        rgba: Vec<u8>,
    ) -> ExternalTextureHandle {
        self.assets.upload_external_rgba8_with_sampler(
            width,
            height,
            srgb,
            filter,
            address_mode,
            rgba,
        )
    }

    pub fn request_backdrop(&mut self, request: BackdropRequest) {
        self.collector
            .set_active_z_guard(Some((self.z_base, z_band_for_base(self.z_base))));
        self.collector.push_backdrop(request);
        self.collector.set_active_z_guard(None);
    }

    #[must_use]
    pub fn viewport_rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.ctx.viewport.x, self.ctx.viewport.y)
    }

    pub fn register_title_bar_binding(
        &mut self,
        root_key: u64,
        minimize_id: u64,
        maximize_id: u64,
        close_id: u64,
        software_drag: bool,
    ) {
        self.register_title_bar_binding_with_meta(
            root_key,
            minimize_id,
            maximize_id,
            close_id,
            software_drag,
            0,
            unbound_widgets::TITLE_BAR_HEIGHT,
        );
    }

    #[expect(clippy::too_many_arguments)]
    pub fn register_title_bar_binding_with_meta(
        &mut self,
        root_key: u64,
        minimize_id: u64,
        maximize_id: u64,
        close_id: u64,
        software_drag: bool,
        z_order: i32,
        height: f32,
    ) {
        self.register_title_bar_binding_with_caption_width(
            root_key,
            minimize_id,
            maximize_id,
            close_id,
            software_drag,
            z_order,
            height,
            0.0,
        );
    }

    #[expect(clippy::too_many_arguments)]
    pub fn register_title_bar_binding_with_caption_width(
        &mut self,
        root_key: u64,
        minimize_id: u64,
        maximize_id: u64,
        close_id: u64,
        software_drag: bool,
        z_order: i32,
        height: f32,
        caption_buttons_width: f32,
    ) {
        *self.title_bar_binding_seq = self.title_bar_binding_seq.saturating_add(1);
        let seq = *self.title_bar_binding_seq;
        self.title_bar_bindings.insert(
            root_key,
            TitleBarBinding {
                minimize_id,
                maximize_id,
                close_id,
                software_drag,
                z_order,
                seq,
                height: if height.is_finite() {
                    height.max(0.0)
                } else {
                    0.0
                },
                caption_buttons_width: if caption_buttons_width.is_finite() {
                    caption_buttons_width.max(0.0)
                } else {
                    0.0
                },
            },
        );
    }

    #[track_caller]
    pub fn render_open_select_popups(&mut self) {
        let registered = core::mem::take(self.registered_selects);
        for (select_key, desc) in registered {
            let is_open = self
                .widget_state
                .borrow()
                .get::<unbound_widgets::SelectState>(select_key)
                .is_some_and(|st| st.open);
            if !is_open {
                continue;
            }
            let select_state = self
                .widget_state
                .borrow()
                .get::<unbound_widgets::SelectState>(select_key)
                .cloned()
                .unwrap_or_default();
            let current_selected = select_state.selected;
            let anchor = self
                .widget_rect(select_key)
                .unwrap_or(Rect::new(0.0, 0.0, 160.0, 32.0));
            let viewport_rect = Rect::new(0.0, 0.0, self.ctx.viewport.x, self.ctx.viewport.y);
            let mut anchored_desc = desc.clone();
            anchored_desc.rect = anchor;
            let scale = if self.ctx.effective_scale.is_finite() && self.ctx.effective_scale > 0.0 {
                self.ctx.effective_scale
            } else {
                1.0
            };
            let font_scale = if self.ctx.font_scale.is_finite() && self.ctx.font_scale > 0.0 {
                self.ctx.font_scale
            } else {
                1.0
            };
            let measured_max_w = {
                let mut text_ctx = unbound_widgets::TextCtx {
                    engine: self.text_engine,
                    cache: self.glyph_cache,
                    atlas_clock: self.atlas_clock,
                    raster_scale: scale,
                    caret_blink_visible: true,
                };
                if (font_scale - 1.0).abs() > f32::EPSILON {
                    let mut option_style = TextStyle::sized(14.0 * font_scale * scale);
                    option_style.weight = 400;
                    anchored_desc
                        .options
                        .iter()
                        .map(|opt| text_ctx.engine.shape(opt, &option_style).width / scale)
                        .fold(0.0_f32, f32::max)
                } else {
                    anchored_desc.measure_longest_option_width(&mut text_ctx)
                }
            };
            let width = anchored_desc.resolved_popup_width(measured_max_w, viewport_rect);
            let total_content_height =
                desc.options.len() as f32 * unbound_widgets::select::SELECT_ROW_HEIGHT;
            let min_height =
                (unbound_widgets::select::SELECT_ROW_HEIGHT * 3.0).min(total_content_height);
            let preferred_placement = anchored_desc.popup_placement_for_width(width, viewport_rect);
            let placed_popup = unbound_widgets::place_adaptive_popup(
                anchor,
                Vec2::new(width, total_content_height),
                Vec2::new(width, min_height),
                viewport_rect,
                preferred_placement,
                unbound_widgets::select::SELECT_POPUP_MARGIN,
            );
            let placed = placed_popup.rect;
            let slide_edge = crate::overlay_motion::slide_edge_from_placement(Some(
                placed_popup.chosen_placement,
            ));
            let mut owner_key = self.current_owner_scope();
            let mut owner_modal_z: Option<u16> = None;
            if let Some(mut cur) = self.world.find_key(select_key) {
                let entries = self.overlays.stack().entries();
                for _ in 0..MAX_BUBBLE_DEPTH {
                    let Some(data) = self.world.get(cur) else {
                        break;
                    };
                    if let Some((idx, entry)) = entries
                        .iter()
                        .enumerate()
                        .find(|(_, e)| e.node == data.desc.key)
                    {
                        owner_key = Some(entry.node);
                        if entry.kind == unbound_widgets::overlay::OverlayKind::Modal {
                            let modal_idx = entries
                                .iter()
                                .take(idx)
                                .filter(|e| e.kind == unbound_widgets::overlay::OverlayKind::Modal)
                                .count();
                            owner_modal_z = Some(Self::resolve_layer_tier_z(
                                unbound_widgets::overlay::OverlayKind::Modal,
                                modal_idx,
                            ));
                        }
                        break;
                    }
                    if data.parent == cur {
                        break;
                    }
                    cur = data.parent;
                }
            }
            let popup_z_u16 = if let Some(modal_z) = owner_modal_z {
                modal_z
                    .saturating_add(LayerTier::MODAL_OWNED_POPUP_OFFSET)
                    .min(LayerTier::MODAL_STACK_MAX)
            } else {
                LayerTier::TRANSIENT_POPUP_BASE
            };
            let popup_z = i32::from(popup_z_u16);
            let popup_key = select_popup_key(select_key);
            let radius = unbound_widgets::ACRYLIC_OVERLAY_RADIUS;
            let popup_desc = RawNodeDesc::container()
                .column()
                .absolute()
                .bounds(
                    placed.origin.x,
                    placed.origin.y,
                    placed.width(),
                    placed.height(),
                )
                .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                    popup_z as u16,
                )))
                .portal_root()
                .flags(NodeFlags::INTERACTIVE | NodeFlags::CLIP)
                .padding(unbound_abi::Edges::all(0.0))
                .gap(0.0)
                .radius(radius);

            let needs_scroll = total_content_height > placed.height() + 0.5;
            let mut option_keys = Vec::with_capacity(desc.options.len());
            let old_scope = self.key_scope;
            let prev_z_base = self.z_base;
            self.key_scope = KeyScope::root();
            self.z_base = popup_z_u16;
            let popup_label = if !desc.label.trim().is_empty() {
                format!("{} options", desc.label.trim())
            } else if !desc.placeholder.trim().is_empty() {
                format!("{} options", desc.placeholder.trim())
            } else {
                "Select options".to_owned()
            };
            let slide_begin_host = self.parent;
            self.pending.push(PendingWidget {
                key: mix_key(
                    popup_key,
                    crate::overlay_motion::POPUP_SLIDE_SCOPE_BEGIN_SALT,
                ),
                node: slide_begin_host,
                spec: WidgetSpec::PopupSlideScopeBegin {
                    panel_key: popup_key,
                    panel_rect: placed,
                    edge: slide_edge,
                },
                z_base: popup_z_u16,
                depth_z: container_depth_z_offset(popup_z_u16, self.depth.saturating_sub(1)),
            });
            let chrome_insert_idx = self.pending.len();
            let popup_node = self.container_semantic(
                popup_key,
                popup_desc,
                SemanticIntent::new(Role::ListBox, popup_label),
                |popup| {
                    let mut emit_options = |list_host: &mut Self| {
                        for (idx, label) in desc.options.iter().enumerate() {
                            let is_selected = current_selected == Some(idx);
                            let is_disabled = desc.option_disabled(idx);
                            let option_key = select_option_key(select_key, idx);
                            option_keys.push(option_key);

                            let tokens = if is_disabled {
                                let static_fill = if is_selected {
                                    unbound_theme::Token::NAV_SELECTED
                                } else {
                                    unbound_theme::Token::NONE
                                };
                                unbound_widgets::ButtonTokens {
                                    fill: static_fill,
                                    fill_hover: static_fill,
                                    fill_pressed: static_fill,
                                    fill_disabled: static_fill,
                                    border: unbound_theme::Token::NONE,
                                    label: unbound_theme::Token::TEXT_DISABLED,
                                    label_disabled: unbound_theme::Token::TEXT_DISABLED,
                                    focus_ring: unbound_theme::Token::NONE,
                                }
                            } else if is_selected {
                                unbound_widgets::ButtonTokens {
                                    fill: unbound_theme::Token::NAV_SELECTED,
                                    fill_hover: unbound_theme::Token::HOVER,
                                    fill_pressed: unbound_theme::Token::PRESSED,
                                    fill_disabled: unbound_theme::Token::NONE,
                                    border: unbound_theme::Token::NONE,
                                    label: unbound_theme::Token::TEXT_PRIMARY,
                                    label_disabled: unbound_theme::Token::ON_DISABLED,
                                    focus_ring: unbound_theme::Token::NONE,
                                }
                            } else {
                                unbound_widgets::ButtonTokens {
                                    fill: unbound_theme::Token::NONE,
                                    fill_hover: unbound_theme::Token::CONTROL_HOVER,
                                    fill_pressed: unbound_theme::Token::SURFACE_SUNKEN,
                                    fill_disabled: unbound_theme::Token::NONE,
                                    border: unbound_theme::Token::NONE,
                                    label: unbound_theme::Token::TEXT_PRIMARY,
                                    label_disabled: unbound_theme::Token::ON_DISABLED,
                                    focus_ring: unbound_theme::Token::NONE,
                                }
                            };

                            let mut btn = ButtonDesc::label(label)
                                .variant(unbound_widgets::ButtonVariant::Subtle)
                                .left_align()
                                .selected(is_selected)
                                .with_selection_indicator(true)
                                .with_font_size(14.0)
                                .with_label_inset(unbound_widgets::select::SELECT_TEXT_INSET)
                                .with_tokens(tokens);
                            btn.radius = 4.0;
                            btn.shadow = 0.0;

                            if is_disabled
                                && desc
                                    .option_disabled_reason(idx)
                                    .is_some_and(|r| !r.is_empty())
                            {
                                list_host
                                    .managed_tooltip_anchors
                                    .insert(option_key, unbound_widgets::TOOLTIP_DELAY_MS as u64);
                            }

                            list_host.declare_semantics(
                                option_key,
                                SemanticIntent::new(Role::ListBoxOption, label.clone())
                                    .with_selected(is_selected)
                                    .with_disabled(is_disabled),
                            );

                            let mut row_desc = RawNodeDesc::container().column();
                            row_desc.width = Dim::percent(100.0);
                            row_desc.height = Dim::px(unbound_widgets::select::SELECT_ROW_HEIGHT);
                            row_desc.padding = unbound_abi::Edges::ltrb(
                                unbound_widgets::select::SELECT_HIGHLIGHT_INSET_X,
                                unbound_widgets::select::SELECT_HIGHLIGHT_INSET_Y,
                                unbound_widgets::select::SELECT_HIGHLIGHT_INSET_X,
                                unbound_widgets::select::SELECT_HIGHLIGHT_INSET_Y,
                            );
                            row_desc.flex_shrink = 0.0;
                            let item_box_key = mix_key(popup_key, (idx as u64) + 1);
                            list_host.container(item_box_key, row_desc, |row| {
                                let mut item_layout = RawNodeDesc::container();
                                item_layout.width = Dim::percent(100.0);
                                item_layout.height = Dim::px(
                                    unbound_widgets::select::SELECT_ROW_HEIGHT
                                        - 2.0 * unbound_widgets::select::SELECT_HIGHLIGHT_INSET_Y,
                                );
                                if is_disabled {
                                    row.add_with_layout(
                                        option_key,
                                        item_layout,
                                        DisabledSelectOptionWidget(btn),
                                    );
                                } else {
                                    row.add_with_layout(option_key, item_layout, btn);
                                }
                            });
                        }
                    };

                    if needs_scroll {
                        let scroll_key = mix_key(popup_key, 0x5343_524C);
                        let scroll_desc = RawNodeDesc::container()
                            .column()
                            .width(Dim::percent(100.0))
                            .height(Dim::percent(100.0))
                            .gap(0.0)
                            .flags(NodeFlags::CLIP | NodeFlags::SCROLL_Y);
                        let (effective_scroll_key, scroll_node) = popup.reconcile_node(
                            scroll_key,
                            scroll_desc,
                            core::panic::Location::caller(),
                        );
                        let parent_saved = core::mem::replace(&mut popup.parent, scroll_node);
                        let mut inner_desc = RawNodeDesc::container()
                            .column()
                            .width(Dim::percent(100.0))
                            .gap(0.0);
                        inner_desc.flex_shrink = 0.0;
                        let content_key = effective_scroll_key
                            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                            .wrapping_add(17);
                        let (_, content_node) = popup.reconcile_node(
                            content_key,
                            inner_desc,
                            core::panic::Location::caller(),
                        );
                        popup.pending.push(PendingWidget {
                            key: effective_scroll_key,
                            node: scroll_node,
                            spec: WidgetSpec::ScrollScopeBegin(Box::new(ScrollScopeBeginSpec {
                                scroll_key: effective_scroll_key,
                                content_node,
                                axis: unbound_widgets::ScrollAxis::Vertical,
                                scrollbar_visibility: unbound_widgets::ScrollBarVisibility::Auto,
                                scrollbar_style: unbound_widgets::ScrollBarStyle::DEFAULT,
                                persistence: unbound_widgets::ScrollPersistence::Ephemeral,
                                viewport_depth_z: container_depth_z_offset(
                                    popup_z_u16,
                                    popup.depth,
                                ),
                                scrollbar_host_rect: None,
                                scrollbar_host_node: None,
                                overscroll_behavior: unbound_widgets::OverscrollBehavior::Auto,
                            })),
                            z_base: popup_z_u16,
                            depth_z: container_depth_z_offset(
                                popup_z_u16,
                                popup.depth.saturating_sub(1),
                            ),
                        });
                        popup.parent = content_node;
                        let prev_depth = popup.depth;
                        popup.depth = popup.depth.saturating_add(1);
                        emit_options(popup);
                        popup.depth = prev_depth;
                        popup.pending.push(PendingWidget {
                            key: effective_scroll_key
                                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                                .wrapping_add(18),
                            node: scroll_node,
                            spec: WidgetSpec::ScrollScopeEnd,
                            z_base: popup_z_u16,
                            depth_z: container_depth_z_offset(
                                popup_z_u16,
                                popup.depth.saturating_sub(1),
                            ),
                        });
                        popup.parent = parent_saved;
                    } else {
                        emit_options(popup);
                    }
                },
            );
            let popup_chrome = unbound_widgets::SurfaceChrome::overlay(Rect::ZERO, popup_z_u16)
                .with_node(popup_key)
                .with_radius(radius)
                .with_shadow(unbound_widgets::ACRYLIC_OVERLAY_SHADOW);
            self.pending.insert(
                chrome_insert_idx,
                PendingWidget {
                    key: popup_key,
                    node: popup_node,
                    spec: WidgetSpec::SurfaceChrome(popup_chrome),
                    z_base: popup_z_u16,
                    depth_z: container_depth_z_offset(popup_z_u16, self.depth.saturating_sub(1)),
                },
            );
            self.pending.push(PendingWidget {
                key: mix_key(popup_key, crate::overlay_motion::POPUP_SLIDE_SCOPE_END_SALT),
                node: slide_begin_host,
                spec: WidgetSpec::PopupSlideScopeEnd,
                z_base: popup_z_u16,
                depth_z: container_depth_z_offset(popup_z_u16, self.depth.saturating_sub(1)),
            });
            self.z_base = prev_z_base;
            self.key_scope = old_scope;
            let _ = self.overlays.register_layer_overlay_with_escape(
                popup_key,
                unbound_widgets::overlay::OverlayLayerKind::Popup,
                popup_z,
                true,
            );
            self.overlays.register_keyboard_session(
                crate::overlay_manager::OverlayKeyboardSession {
                    overlay_node: popup_key,
                    kind: crate::overlay_manager::OverlayKeyboardSessionKind::Select,
                    host_node: select_key,
                    default_action: unbound_input::DefaultActionPolicy::None,
                    escape_policy: unbound_input::EscapePolicy::Dismiss,
                    opened_frame_id: self.overlays.current_frame_id(),
                },
            );
            let disabled_options: Vec<usize> = (0..desc.options.len())
                .filter(|&idx| desc.option_disabled(idx))
                .collect();
            self.active_select_popups.push(ActiveSelectPopup {
                select_key,
                bounds: placed,
                option_keys,
                popup_key,
                popup_node,
                owner_key,
                popup_z: popup_z_u16,
                required_min_width: measured_max_w.ceil()
                    + (unbound_widgets::select::SELECT_HIGHLIGHT_INSET_X
                        + unbound_widgets::select::SELECT_TEXT_INSET)
                        * 2.0,
                disabled_options,
                disabled_reasons: desc.disabled_reasons.clone(),
            });
        }
    }
}

#[cfg(test)]
mod redaction_scope_tests {
    use super::ViewBuilder;
    use crate::{Live, Role};
    use unbound_anim::{CategoryMotionPolicy, MotionCategory, MotionPolicy};
    use unbound_widgets::RedactionMode;

    #[test]
    fn redaction_mode_follows_motion_policy_and_decorative_category() {
        let normal = ViewBuilder::build_redaction_mode_for_scope(MotionPolicy::normal(), 0.42);
        assert!(normal.should_animate_shimmer());
        assert_eq!(
            normal,
            RedactionMode::Placeholder {
                animated: true,
                shimmer_phase: Some(0.42),
                wave_origin_x: None,
                wave_span_px: None,
                reduced_motion: false,
            }
        );

        let reduced = ViewBuilder::build_redaction_mode_for_scope(MotionPolicy::reduced(), 0.42);
        assert!(!reduced.should_animate_shimmer());

        let deco_off = MotionPolicy::normal().with_category(
            MotionCategory::Decorative,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mode_deco_off = ViewBuilder::build_redaction_mode_for_scope(deco_off, 0.42);
        assert!(!mode_deco_off.should_animate_shimmer());
    }

    #[test]
    fn redaction_status_intent_sets_status_polite_and_busy() {
        let busy = ViewBuilder::build_redaction_status_intent("Loading items", true);
        assert_eq!(busy.role, Some(Role::Status));
        assert_eq!(busy.live, Some(Live::Polite));
        assert_eq!(busy.value.as_deref(), Some("busy"));
        assert!(
            busy.tags
                .as_deref()
                .is_some_and(|tags| tags.iter().any(|tag| tag == "busy"))
        );

        let idle = ViewBuilder::build_redaction_status_intent("Loading items", false);
        assert_eq!(idle.role, Some(Role::Status));
        assert_eq!(idle.live, Some(Live::Polite));
        assert!(idle.value.is_none());
        assert!(
            !idle
                .tags
                .as_deref()
                .is_some_and(|tags| tags.iter().any(|tag| tag == "busy"))
        );
    }
}
