use std::time::Instant;

use unbound_math::{Rect, Vec2};
use unbound_widgets::ControlState;

pub use unbound_app::{
    CategoryMotionPolicy, ContentPageSpec, ContentTransitionHostDesc, ContentTransitionHostState,
    ContentTransitionSyncResult, DEFAULT_LOADING_DELAY_MS, DEFAULT_LOADING_MIN_VISIBLE_MS,
    LOADING_ENTRANCE_OFFSET_Y, LoadingGateConfig, LoadingGatePhase, LoadingGateState,
    LoadingOverlayDesc, LoadingOverlayWidget, LoadingPlaceholder, LoadingRevealMode,
    LoadingScopeState, LoadingTier, LoadingTierPolicy, LoadingVisualStrategy, MotionCategory,
    MotionPolicy, MountPhase, MountPolicy, MountPolicyController, MountSyncOutcome, NavigationAxis,
    NavigationTransitionInfo, PageTransitionFrame, PageTransitionState, PageTransitionTransform,
    PersistedUiStateSnapshot, SKELETON_ACTIVE_DUTY, SKELETON_DEFAULT_WAVE_SPAN_PX, SKELETON_PERIOD,
    SKELETON_SHIMMER, SKELETON_SHIMMER_BAND_PX, SKELETON_SHIMMER_EXPONENT, SPINNER_PERIOD,
    ScopedFreeze, SkeletonBlockSpec, SkeletonBoxWidget, SkeletonDesc, SkeletonPreset,
    SkeletonPresetWidget, SkeletonState, SpinnerDesc, SpinnerState, SpinnerWidget, TransitionMode,
    infer_horizontal_transition, infer_navigation_transition, infer_vertical_transition,
};
pub use unbound_app::{CommandId, KeyChord, NavigationContentPageConfig};
pub use unbound_widgets::PersistKey;
pub use unbound_widgets::navigation_view::{
    DEFAULT_NAVIGATION_VIEW_REORDER_PERSIST_KEY, NAVIGATION_VIEW_SETTINGS_ID,
    NavigationViewBackButtonVisible, NavigationViewContextMenuState, NavigationViewDesc,
    NavigationViewDisplayMode, NavigationViewEvent, NavigationViewIcon,
    NavigationViewInlineRenameState, NavigationViewItem, NavigationViewItemHeader,
    NavigationViewItemSeparator, NavigationViewLayout, NavigationViewMenuItem,
    NavigationViewPaneDisplayMode, NavigationViewReorderPersistence, NavigationViewReorderZone,
    NavigationViewState, emit_navigation_view,
};
pub use unbound_widgets::reorder::{
    LinearOrderOverlay, PersistedReorderLayout, ReorderLayoutOverlay, ReorderMenuAction,
    ReorderMenuLabels, ReorderMoveDirection,
};

use crate::canvas::UiCanvas;

const DEFAULT_NAV_SHELL_NODE_ID: u64 = 0x4E41_5653_0001;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NavigationContentLayout {
    Centered { max_width: f32 },
    FullWidth,
}

impl Default for NavigationContentLayout {
    fn default() -> Self {
        Self::Centered {
            max_width: unbound_theme::typography::geometry::READABLE_FORM_MAX_WIDTH,
        }
    }
}

impl NavigationContentLayout {
    #[must_use]
    pub fn apply(&self, bounds: Rect) -> Rect {
        match *self {
            Self::Centered { max_width } => {
                let limit = if max_width.is_finite() && max_width > 0.0 {
                    max_width
                } else {
                    unbound_theme::typography::geometry::READABLE_FORM_MAX_WIDTH
                };
                if bounds.width() <= limit {
                    bounds
                } else {
                    let offset_x = (bounds.width() - limit) * 0.5;
                    Rect::new(
                        bounds.origin.x + offset_x,
                        bounds.origin.y,
                        limit,
                        bounds.height(),
                    )
                }
            }
            Self::FullWidth => bounds,
        }
    }
}

#[derive(Clone, Debug)]
pub struct NavigationShell {
    desc: NavigationViewDesc,
    state: NavigationViewState,
    node_id: u64,
    last_layout: NavigationViewLayout,
    last_tick: Option<Instant>,
    motion_policy: MotionPolicy,
    page_transition: PageTransitionState,
    content_layout: NavigationContentLayout,
}

impl NavigationShell {
    #[must_use]
    pub fn new(menu_items: Vec<NavigationViewMenuItem>) -> Self {
        let mut desc = NavigationViewDesc::new(Rect::ZERO, menu_items);
        desc.pane_display_mode = NavigationViewPaneDisplayMode::Left;
        desc.is_pane_open = true;
        desc.is_settings_visible = false;
        desc.is_back_button_visible = NavigationViewBackButtonVisible::Collapsed;
        let state = NavigationViewState::from_desc(&desc);
        let last_layout = desc.compute_layout(&state);
        let initial_selected = state.effective_selected_id(&desc).unwrap_or(0);
        Self {
            desc,
            state,
            node_id: DEFAULT_NAV_SHELL_NODE_ID,
            last_layout,
            last_tick: None,
            motion_policy: MotionPolicy::normal(),
            page_transition: PageTransitionState::new(initial_selected),
            content_layout: NavigationContentLayout::default(),
        }
    }

    #[must_use]
    pub fn with_header(mut self, header: impl Into<String>) -> Self {
        self.desc = self.desc.header(header);
        self
    }

    #[must_use]
    pub fn with_pane_title(mut self, title: impl Into<String>) -> Self {
        self.desc = self.desc.pane_title(title);
        self
    }

    #[must_use]
    pub fn with_footer_items(mut self, items: Vec<NavigationViewMenuItem>) -> Self {
        self.desc = self.desc.footer_menu_items(items);
        self
    }

    #[must_use]
    pub fn with_pane_display_mode(mut self, mode: NavigationViewPaneDisplayMode) -> Self {
        self.desc.pane_display_mode = mode;
        self
    }

    #[must_use]
    pub fn with_settings_visible(mut self, visible: bool) -> Self {
        self.desc.is_settings_visible = visible;
        self
    }

    #[must_use]
    pub fn with_settings_label(mut self, label: impl Into<String>) -> Self {
        self.desc = self.desc.settings_label(label);
        self
    }

    #[must_use]
    pub const fn with_content_layout(mut self, layout: NavigationContentLayout) -> Self {
        self.content_layout = layout;
        self
    }

    #[must_use]
    pub const fn with_full_width_content(mut self) -> Self {
        self.content_layout = NavigationContentLayout::FullWidth;
        self
    }

    pub fn set_content_layout(&mut self, layout: NavigationContentLayout) {
        self.content_layout = layout;
    }

    #[must_use]
    pub const fn content_layout(&self) -> NavigationContentLayout {
        self.content_layout
    }

    #[must_use]
    pub fn with_selected(mut self, item_id: u64) -> Self {
        self.desc.selected_item_id = Some(item_id);
        self.state
            .select_item(Some(item_id), item_id == NAVIGATION_VIEW_SETTINGS_ID);
        let _ = self.state.drain_events();
        self.page_transition = PageTransitionState::new(item_id)
            .with_mode(self.page_transition.mode())
            .with_policy(self.motion_policy);
        self
    }

    #[must_use]
    pub fn with_allow_reorder(mut self, allow: bool) -> Self {
        self.desc = self.desc.with_allow_reorder(allow);
        self
    }

    #[must_use]
    pub fn with_reorder_persist_key(mut self, key: impl Into<PersistKey>) -> Self {
        self.desc = self.desc.with_reorder_persist_key(key);
        self
    }

    #[must_use]
    pub fn with_reorder_persist_prefix(mut self, prefix: &str) -> Self {
        self.desc = self.desc.with_reorder_persist_prefix(prefix);
        self
    }

    #[must_use]
    pub fn with_reorder_persistence(
        mut self,
        persistence: NavigationViewReorderPersistence,
    ) -> Self {
        self.desc = self.desc.with_reorder_persistence(persistence);
        self
    }

    #[must_use]
    pub fn with_reorder_menu_labels(mut self, labels: ReorderMenuLabels) -> Self {
        self.desc = self.desc.with_reorder_menu_labels(labels);
        self
    }

    #[must_use]
    pub fn with_motion_policy(mut self, policy: MotionPolicy) -> Self {
        self.set_motion_policy(policy);
        self
    }

    #[must_use]
    pub fn with_transition_mode(mut self, mode: TransitionMode) -> Self {
        self.page_transition.set_mode(mode);
        self
    }

    pub fn sync_bounds(&mut self, bounds: Rect) -> &NavigationViewLayout {
        self.desc.rect = bounds;
        self.state.sync_viewport(&self.desc, bounds.size.x);
        self.last_layout = self.desc.compute_layout(&self.state);
        &self.last_layout
    }

    #[must_use]
    pub fn selected_id(&self) -> Option<u64> {
        self.state.effective_selected_id(&self.desc)
    }

    pub fn select(&mut self, item_id: u64) {
        let prev_id = self.selected_id();
        self.desc.selected_item_id = Some(item_id);
        self.state
            .select_item(Some(item_id), item_id == NAVIGATION_VIEW_SETTINGS_ID);
        if prev_id != Some(item_id) {
            let info = self.desc.infer_transition(prev_id, item_id);
            self.page_transition.navigate_with_mode(
                item_id,
                info,
                self.page_transition.mode(),
                prev_id.is_some(),
            );
        }
    }

    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.motion_policy = policy;
        self.state.set_motion_policy(self.motion_policy, &self.desc);
        self.page_transition.set_policy(self.motion_policy);
        self.last_layout = self.desc.compute_layout(&self.state);
    }

    #[must_use]
    pub const fn motion_policy(&self) -> MotionPolicy {
        self.motion_policy
    }

    pub fn set_transition_mode(&mut self, mode: TransitionMode) {
        self.page_transition.set_mode(mode);
    }

    #[must_use]
    pub const fn page_transition(&self) -> &PageTransitionState {
        &self.page_transition
    }

    pub fn page_transition_mut(&mut self) -> &mut PageTransitionState {
        &mut self.page_transition
    }

    #[must_use]
    pub fn current_transition_frame(&self) -> PageTransitionFrame {
        self.page_transition.current_frame()
    }

    #[must_use]
    pub fn is_animating(&self) -> bool {
        self.state.is_animating() || self.page_transition.is_animating()
    }

    #[must_use]
    pub const fn is_reorder_dirty(&self) -> bool {
        self.state.is_reorder_dirty()
    }

    pub fn take_reorder_dirty(&mut self) -> bool {
        self.state.take_reorder_dirty()
    }

    #[must_use]
    pub const fn reorder_revision(&self) -> u64 {
        self.state.reorder_revision()
    }

    #[must_use]
    pub fn reorder_persist_key(&self) -> Option<&PersistKey> {
        self.desc.reorder_persist_key()
    }

    #[must_use]
    pub fn footer_reorder_persist_key(&self) -> Option<PersistKey> {
        self.desc.footer_reorder_persist_key()
    }

    pub fn export_to_snapshot(&self, snapshot: &mut PersistedUiStateSnapshot) {
        if !self.desc.allow_reorder || !self.desc.reorder_persistence.is_persistent() {
            return;
        }
        if let Some(key) = self.desc.reorder_persist_key() {
            if let Some(overlay) = self.state.export_reorder_overlay(&self.desc) {
                snapshot
                    .reorder_layouts
                    .insert(key.clone(), PersistedReorderLayout::Hierarchical(overlay));
            } else {
                snapshot.reorder_layouts.remove(key);
            }
        }
        if let Some(footer_key) = self.desc.footer_reorder_persist_key() {
            if let Some(overlay) = self.state.export_footer_reorder_overlay(&self.desc) {
                snapshot
                    .reorder_layouts
                    .insert(footer_key, PersistedReorderLayout::Linear(overlay));
            } else {
                snapshot.reorder_layouts.remove(&footer_key);
            }
        }
    }

    pub fn hydrate_from_snapshot(&mut self, snapshot: &PersistedUiStateSnapshot) {
        if !self.desc.reorder_persistence.is_persistent() {
            return;
        }
        if let Some(key) = self.desc.reorder_persist_key()
            && let Some(PersistedReorderLayout::Hierarchical(overlay)) =
                snapshot.reorder_layouts.get(key)
        {
            self.state.hydrate_reorder_overlay(&self.desc, overlay);
        }
        if let Some(footer_key) = self.desc.footer_reorder_persist_key()
            && let Some(PersistedReorderLayout::Linear(overlay)) =
                snapshot.reorder_layouts.get(&footer_key)
        {
            self.state.hydrate_footer_reorder_overlay(overlay);
        }
        self.last_layout = self.desc.compute_layout(&self.state);
    }

    #[must_use]
    pub const fn content_rect(&self) -> Rect {
        self.last_layout.content_rect
    }

    #[must_use]
    pub const fn content_inner_rect(&self) -> Rect {
        self.last_layout.content_inner_rect
    }

    #[must_use]
    pub fn content_body_rect(&self) -> Rect {
        self.last_layout.content_body_rect()
    }

    #[must_use]
    pub fn centered_content_rect(&self) -> Rect {
        self.content_layout
            .apply(self.last_layout.content_inner_rect)
    }

    #[must_use]
    pub fn centered_content_body_rect(&self) -> Rect {
        self.content_layout
            .apply(self.last_layout.content_body_rect())
    }

    #[must_use]
    pub const fn pane_rect(&self) -> Rect {
        self.last_layout.pane_rect
    }

    #[must_use]
    pub const fn is_pane_open(&self) -> bool {
        self.state.is_pane_open
    }

    pub fn set_animations_enabled(&mut self, enabled: bool) {
        self.state.set_animations_enabled(enabled, &self.desc);
        self.last_layout = self.desc.compute_layout(&self.state);
    }

    pub fn snap_animations(&mut self) {
        self.state.snap_animations(&self.desc);
        self.last_layout = self.desc.compute_layout(&self.state);
    }

    pub fn tick(&mut self, dt_secs: f32) -> bool {
        let clamped = if dt_secs.is_finite() {
            dt_secs.clamp(0.0, 0.1)
        } else {
            0.0
        };
        let nav_active = self
            .state
            .tick_with_policy(clamped, &self.desc, self.motion_policy);
        let transition_active = self
            .page_transition
            .tick_with_policy(clamped, self.motion_policy);
        self.last_layout = self.desc.compute_layout(&self.state);
        nav_active || transition_active
    }

    pub fn tick_now(&mut self) -> bool {
        let now = Instant::now();
        let dt = self
            .last_tick
            .map_or(1.0 / 60.0, |prev| {
                now.saturating_duration_since(prev).as_secs_f32()
            })
            .clamp(1.0 / 240.0, 0.05);
        let active = self.tick(dt);
        self.last_tick = active.then_some(now);
        active
    }

    #[must_use]
    pub const fn layout(&self) -> &NavigationViewLayout {
        &self.last_layout
    }

    #[must_use]
    pub const fn desc(&self) -> &NavigationViewDesc {
        &self.desc
    }

    pub fn desc_mut(&mut self) -> &mut NavigationViewDesc {
        &mut self.desc
    }

    #[must_use]
    pub const fn state(&self) -> &NavigationViewState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut NavigationViewState {
        &mut self.state
    }

    pub fn on_pointer_move(&mut self, bounds: Rect, pos: Vec2, now_ms: u64) -> bool {
        self.desc.rect = bounds;
        self.state.sync_viewport(&self.desc, bounds.size.x);
        let layout = self.desc.compute_layout(&self.state);
        let mut changed = self
            .state
            .handle_pointer_move(&self.desc, &layout, pos, now_ms);

        let hovered = layout
            .rows
            .iter()
            .find(|row| row.is_enabled() && row.rect.contains_point(pos))
            .and_then(|row| row.item_id());
        if self.state.hovered_item_id != hovered {
            self.state.hovered_item_id = hovered;
            changed = true;
        }
        self.last_layout = layout;
        changed
    }

    pub fn on_pointer_down(
        &mut self,
        bounds: Rect,
        pos: Vec2,
        now_ms: u64,
    ) -> Vec<NavigationViewEvent> {
        let prev_selected = self.selected_id();
        self.desc.rect = bounds;
        self.state.sync_viewport(&self.desc, bounds.size.x);
        let layout = self.desc.compute_layout(&self.state);
        let _ = self
            .state
            .handle_pointer_down(&self.desc, &layout, pos, now_ms);
        self.finish_navigation_events(prev_selected)
    }

    pub fn on_pointer_drag(&mut self, bounds: Rect, pos: Vec2, now_ms: u64) -> bool {
        self.desc.rect = bounds;
        self.state.sync_viewport(&self.desc, bounds.size.x);
        let layout = self.desc.compute_layout(&self.state);
        let changed = self
            .state
            .handle_pointer_drag(&self.desc, &layout, pos, now_ms);
        self.last_layout = self.desc.compute_layout(&self.state);
        changed
    }

    pub fn on_pointer_up(
        &mut self,
        bounds: Rect,
        pos: Vec2,
        now_ms: u64,
    ) -> Vec<NavigationViewEvent> {
        let prev_selected = self.selected_id();
        self.desc.rect = bounds;
        self.state.sync_viewport(&self.desc, bounds.size.x);
        let layout = self.desc.compute_layout(&self.state);
        let _ = self
            .state
            .handle_pointer_up_with_desc(&self.desc, &layout, pos, now_ms);
        self.finish_navigation_events(prev_selected)
    }

    pub fn on_context_menu(&mut self, bounds: Rect, pos: Vec2) -> bool {
        self.desc.rect = bounds;
        self.state.sync_viewport(&self.desc, bounds.size.x);
        let layout = self.desc.compute_layout(&self.state);
        let changed = self.state.handle_context_menu(&self.desc, &layout, pos);
        self.last_layout = self.desc.compute_layout(&self.state);
        changed
    }

    pub fn on_key_down(&mut self, bounds: Rect, chord: KeyChord) -> Vec<NavigationViewEvent> {
        let prev_selected = self.selected_id();
        self.desc.rect = bounds;
        self.state.sync_viewport(&self.desc, bounds.size.x);
        let layout = self.desc.compute_layout(&self.state);
        let _ = self.state.handle_key_down(&self.desc, &layout, chord);
        self.finish_navigation_events(prev_selected)
    }

    pub fn on_reorder_command(&mut self, bounds: Rect, command_id: &CommandId) -> bool {
        self.desc.rect = bounds;
        self.state.sync_viewport(&self.desc, bounds.size.x);
        let layout = self.desc.compute_layout(&self.state);
        let changed = self
            .state
            .handle_reorder_command(&self.desc, &layout, command_id);
        self.last_layout = self.desc.compute_layout(&self.state);
        changed
    }

    pub fn on_click(&mut self, bounds: Rect, pos: Vec2) -> Vec<NavigationViewEvent> {
        let prev_selected = self.selected_id();
        self.desc.rect = bounds;
        self.state.sync_viewport(&self.desc, bounds.size.x);
        let layout = self.desc.compute_layout(&self.state);
        let _ = self.state.handle_pointer_down(&self.desc, &layout, pos, 0);
        let _ = self
            .state
            .handle_pointer_up_with_desc(&self.desc, &layout, pos, 0);
        self.finish_navigation_events(prev_selected)
    }

    fn finish_navigation_events(&mut self, prev_selected: Option<u64>) -> Vec<NavigationViewEvent> {
        let events = self.state.drain_events();
        let next_selected = self.selected_id();
        if let Some(next_id) = next_selected
            && prev_selected != Some(next_id)
        {
            let info = self.desc.infer_transition(prev_selected, next_id);
            self.page_transition.navigate_with_mode(
                next_id,
                info,
                self.page_transition.mode(),
                prev_selected.is_some(),
            );
        }
        if !self
            .motion_policy
            .should_snap_for(MotionCategory::Movement, false)
            && events.iter().any(|ev| {
                matches!(
                    ev,
                    NavigationViewEvent::PaneOpening
                        | NavigationViewEvent::PaneClosing
                        | NavigationViewEvent::SelectionChanged { .. }
                )
            })
        {
            let _ = self
                .state
                .tick_with_policy(1.0 / 60.0, &self.desc, self.motion_policy);
            self.last_tick = Some(Instant::now());
        }
        self.last_layout = self.desc.compute_layout(&self.state);
        events
    }

    pub fn draw(&mut self, bounds: Rect, canvas: &mut UiCanvas<'_>) -> NavigationViewLayout {
        self.desc.rect = bounds;
        self.state.sync_viewport(&self.desc, bounds.size.x);
        let nav_out = {
            let mut text_ctx = canvas.text_ctx();
            emit_navigation_view(
                self.node_id,
                &self.desc,
                ControlState::default(),
                &self.state,
                &mut text_ctx,
            )
        };
        self.last_layout = nav_out.layout.clone();
        canvas.widget(nav_out.output);
        nav_out.layout
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::TextSystem;

    #[test]
    fn navigation_shell_layouts_clicks_and_draws_without_gpu() {
        let items = vec![
            NavigationViewMenuItem::Item(NavigationViewItem::new(1, "Home").with_glyph("H")),
            NavigationViewMenuItem::Item(NavigationViewItem::new(2, "Library").with_glyph("L")),
        ];
        let mut shell = NavigationShell::new(items)
            .with_header("Overview")
            .with_selected(1);

        let bounds = Rect::new(0.0, 32.0, 1080.0, 688.0);
        let layout = shell.sync_bounds(bounds).clone();
        assert!(layout.pane_rect.size.x > 0.0);
        assert!(layout.content_rect.size.x > 0.0);
        assert!(layout.content_inner_rect.size.x > 0.0);
        assert_eq!(shell.selected_id(), Some(1));

        let second_row = layout
            .rows
            .iter()
            .find(|row| row.item_id() == Some(2))
            .expect("second nav row");
        let events = shell.on_click(bounds, second_row.rect.center());
        assert!(!events.is_empty());
        assert_eq!(shell.selected_id(), Some(2));

        let mut text = TextSystem::new();
        let mut icon_atlas = unbound_icons::IconAtlas::new();
        icon_atlas.begin_frame(1);
        let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.0);
        let drawn_layout = shell.draw(bounds, &mut canvas);
        assert_eq!(drawn_layout.content_rect, shell.content_rect());
    }

    #[test]
    fn navigation_shell_pane_toggle_collapses_and_expands_with_tick() {
        let items = vec![
            NavigationViewMenuItem::Item(NavigationViewItem::new(1, "Home")),
            NavigationViewMenuItem::Item(NavigationViewItem::new(2, "Logs")),
        ];
        let mut shell = NavigationShell::new(items)
            .with_pane_display_mode(NavigationViewPaneDisplayMode::Auto)
            .with_selected(1);

        let bounds = Rect::new(0.0, 32.0, 1120.0, 688.0);
        let initial = shell.sync_bounds(bounds).clone();
        assert!(shell.is_pane_open());
        let expanded_w = initial.pane_rect.size.x;
        let toggle_rect = initial.pane_toggle_rect.expect("pane toggle button rect");

        let close_events = shell.on_click(bounds, toggle_rect.center());
        assert!(
            close_events
                .iter()
                .any(|ev| matches!(ev, NavigationViewEvent::PaneClosing))
        );
        assert!(!shell.is_pane_open());
        for _ in 0..120 {
            if !shell.tick(1.0 / 60.0) {
                break;
            }
        }
        let compact_w = shell.pane_rect().size.x;
        assert!(
            compact_w < expanded_w * 0.5,
            "expected compact pane width < half of expanded ({compact_w} vs {expanded_w})"
        );

        let reopen_toggle = shell
            .layout()
            .pane_toggle_rect
            .expect("compact toggle rect");
        let open_events = shell.on_click(bounds, reopen_toggle.center());
        assert!(
            open_events
                .iter()
                .any(|ev| matches!(ev, NavigationViewEvent::PaneOpening))
        );
        assert!(shell.is_pane_open());
        for _ in 0..120 {
            if !shell.tick(1.0 / 60.0) {
                break;
            }
        }
        assert!(
            (shell.pane_rect().size.x - expanded_w).abs() < 2.0,
            "expected pane width to restore near {expanded_w}, got {}",
            shell.pane_rect().size.x
        );
    }

    #[test]
    fn navigation_shell_infers_transitions_and_respects_motion_policy() {
        let items = vec![
            NavigationViewMenuItem::Item(NavigationViewItem::new(1, "Home")),
            NavigationViewMenuItem::Item(NavigationViewItem::new(2, "Files")),
            NavigationViewMenuItem::Item(NavigationViewItem::new(3, "Settings")),
        ];
        let mut shell = NavigationShell::new(items)
            .with_pane_display_mode(NavigationViewPaneDisplayMode::Top)
            .with_selected(1);

        shell.select(2);
        assert_eq!(
            shell.page_transition().transition(),
            NavigationTransitionInfo::SlideFromRight
        );
        let frame = shell.current_transition_frame();
        assert_eq!(frame.effective_mode, TransitionMode::SingleEnter);
        assert_eq!(frame.incoming_route_id, 2);
        assert_eq!(frame.outgoing_route_id, None);
        assert_eq!(frame.outgoing, None);
        assert!(shell.is_animating());

        let mut steps = 0;
        while shell.tick(0.05) {
            steps += 1;
            assert!(steps < 120, "navigation shell must converge to idle");
        }
        assert!(!shell.is_animating());
        assert!(!shell.tick(0.016));

        shell.set_motion_policy(MotionPolicy::reduced());
        shell.select(1);
        assert!(!shell.is_animating());
        assert!(!shell.tick(0.016));
        assert_eq!(shell.current_transition_frame().outgoing_route_id, None);
    }

    #[test]
    fn navigation_shell_reorder_defaults_and_snapshot_round_trip() {
        let make_items = || {
            vec![
                NavigationViewMenuItem::Item(NavigationViewItem::new(1, "Home").with_id("home")),
                NavigationViewMenuItem::Item(NavigationViewItem::new(2, "Files").with_id("files")),
                NavigationViewMenuItem::Item(NavigationViewItem::new(3, "Logs").with_id("logs")),
            ]
        };
        let bounds = Rect::new(0.0, 32.0, 1080.0, 688.0);
        let mut shell = NavigationShell::new(make_items()).with_selected(1);

        assert!(shell.desc().allow_reorder);
        assert_eq!(
            shell.reorder_persist_key().map(PersistKey::as_str),
            Some(DEFAULT_NAVIGATION_VIEW_REORDER_PERSIST_KEY)
        );
        assert!(!shell.is_reorder_dirty());
        assert_eq!(shell.reorder_revision(), 0);

        let layout = shell.sync_bounds(bounds).clone();
        let row1 = layout
            .rows
            .iter()
            .find(|r| r.item_id() == Some(1))
            .expect("row 1")
            .rect;
        let row3 = layout
            .rows
            .iter()
            .find(|r| r.item_id() == Some(3))
            .expect("row 3")
            .rect;

        let down_events = shell.on_pointer_down(bounds, row1.center(), 1_000);
        assert!(down_events.is_empty());
        assert!(shell.on_pointer_drag(
            bounds,
            Vec2::new(row3.center().x, row3.max().y - 2.0),
            1_060,
        ));
        let up_events = shell.on_pointer_up(
            bounds,
            Vec2::new(row3.center().x, row3.max().y - 2.0),
            1_200,
        );
        assert!(up_events.is_empty());
        assert!(shell.is_reorder_dirty());
        assert_eq!(shell.reorder_revision(), 1);
        assert!(shell.take_reorder_dirty());
        assert!(!shell.is_reorder_dirty());

        let order_after: Vec<u64> = shell
            .layout()
            .rows
            .iter()
            .filter_map(|r| r.item_id())
            .collect();
        assert_eq!(order_after, vec![2, 3, 1]);

        let mut snapshot = PersistedUiStateSnapshot::default();
        shell.export_to_snapshot(&mut snapshot);
        assert!(snapshot.reorder_layouts.contains_key(&PersistKey::new(
            DEFAULT_NAVIGATION_VIEW_REORDER_PERSIST_KEY
        )));

        let mut restored = NavigationShell::new(make_items()).with_selected(1);
        restored.sync_bounds(bounds);
        restored.hydrate_from_snapshot(&snapshot);
        assert!(!restored.is_reorder_dirty());
        assert_eq!(restored.reorder_revision(), 0);
        let restored_order: Vec<u64> = restored
            .layout()
            .rows
            .iter()
            .filter_map(|r| r.item_id())
            .collect();
        assert_eq!(restored_order, vec![2, 3, 1]);

        let mut ephemeral = NavigationShell::new(make_items())
            .with_reorder_persistence(NavigationViewReorderPersistence::Ephemeral);
        assert_eq!(ephemeral.reorder_persist_key(), None);
        let mut ephemeral_snapshot = PersistedUiStateSnapshot::default();
        ephemeral.export_to_snapshot(&mut ephemeral_snapshot);
        assert!(ephemeral_snapshot.reorder_layouts.is_empty());
        ephemeral.hydrate_from_snapshot(&snapshot);
        ephemeral.sync_bounds(bounds);
        let ephemeral_order: Vec<u64> = ephemeral
            .layout()
            .rows
            .iter()
            .filter_map(|r| r.item_id())
            .collect();
        assert_eq!(ephemeral_order, vec![1, 2, 3]);
    }

    #[test]
    fn tick_guards_non_finite_delta_time() {
        let items = vec![
            NavigationViewMenuItem::Item(NavigationViewItem::new(1, "Home").with_id("home")),
            NavigationViewMenuItem::Item(NavigationViewItem::new(2, "Files").with_id("files")),
        ];
        let mut shell = NavigationShell::new(items).with_selected(1);
        shell.sync_bounds(Rect::new(0.0, 0.0, 960.0, 640.0));
        let _ = shell.tick(f32::NAN);
        let _ = shell.tick(f32::INFINITY);
        assert!(shell.layout().pane_rect.size.x.is_finite());
        assert!(shell.layout().content_rect.size.x.is_finite());
    }

    #[test]
    fn navigation_shell_centers_content_by_default_and_allows_full_width_opt_out() {
        let items = vec![NavigationViewMenuItem::Item(
            NavigationViewItem::new(1, "Home").with_id("home"),
        )];
        let mut shell = NavigationShell::new(items).with_selected(1);
        shell.sync_bounds(Rect::new(0.0, 0.0, 1800.0, 900.0));

        let inner = shell.content_inner_rect();
        let centered = shell.centered_content_rect();
        assert!(inner.width() > 1000.0);
        assert!((centered.width() - 1000.0).abs() < 1e-3);
        assert!(centered.origin.x > inner.origin.x);
        assert!((centered.center().x - inner.center().x).abs() < 1e-3);

        let mut full_shell = shell.with_full_width_content();
        full_shell.sync_bounds(Rect::new(0.0, 0.0, 1800.0, 900.0));
        assert_eq!(
            full_shell.centered_content_rect(),
            full_shell.content_inner_rect()
        );
    }
}
