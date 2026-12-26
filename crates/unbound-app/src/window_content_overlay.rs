use unbound_math::{Rect, Vec2};
use unbound_widgets::{TITLE_BAR_HEIGHT, WORKSPACE_Z_WINDOW_CONTENT_OVERLAY};

pub const WINDOW_CONTENT_OVERLAY_Z_BASE: u16 = WORKSPACE_Z_WINDOW_CONTENT_OVERLAY;

const _: () = {
    assert!(WINDOW_CONTENT_OVERLAY_Z_BASE >= unbound_abi::LayerTier::PAGE_CHROME_BASE);
    assert!(WINDOW_CONTENT_OVERLAY_Z_BASE <= unbound_abi::LayerTier::PAGE_CHROME_MAX);
    assert!(WINDOW_CONTENT_OVERLAY_Z_BASE < 1000 || WINDOW_CONTENT_OVERLAY_Z_BASE > 1023);
    assert!(WINDOW_CONTENT_OVERLAY_Z_BASE + 128 <= crate::flyout::WINDOW_CONTENT_OVERLAY_Z_MAX);
};

pub const WINDOW_CONTENT_OVERLAY_FREEZE_SCOPE_ID: u64 =
    crate::state_store::WINDOW_OCCLUSION_FREEZE_SCOPE_ID;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum WindowContentOverlayMode {
    #[default]
    BelowTitleBar,
    FullWindow,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct WindowContentOverlayDesc {
    pub key: u64,
    pub mode: WindowContentOverlayMode,
    pub opaque_occludes_background: bool,
    pub title_bar_height: f32,
    pub escape_dismissible: bool,
    pub allow_file_drop: bool,
    pub blocks_unfocused_keys: bool,
    pub z_index: u16,
}

impl WindowContentOverlayDesc {
    #[must_use]
    pub const fn new(key: u64) -> Self {
        Self {
            key,
            mode: WindowContentOverlayMode::BelowTitleBar,
            opaque_occludes_background: true,
            title_bar_height: TITLE_BAR_HEIGHT,
            escape_dismissible: true,
            allow_file_drop: false,
            blocks_unfocused_keys: false,
            z_index: WINDOW_CONTENT_OVERLAY_Z_BASE,
        }
    }

    #[must_use]
    pub const fn mode(mut self, mode: WindowContentOverlayMode) -> Self {
        self.mode = mode;
        self
    }

    #[must_use]
    pub const fn below_title_bar(mut self) -> Self {
        self.mode = WindowContentOverlayMode::BelowTitleBar;
        self
    }

    #[must_use]
    pub const fn full_window(mut self) -> Self {
        self.mode = WindowContentOverlayMode::FullWindow;
        self
    }

    #[must_use]
    pub const fn opaque_occludes_background(mut self, opaque: bool) -> Self {
        self.opaque_occludes_background = opaque;
        self
    }

    #[must_use]
    pub const fn title_bar_height(mut self, height: f32) -> Self {
        self.title_bar_height = height;
        self
    }

    #[must_use]
    pub const fn escape_dismissible(mut self, dismissible: bool) -> Self {
        self.escape_dismissible = dismissible;
        self
    }

    #[must_use]
    pub const fn allow_file_drop(mut self, allow: bool) -> Self {
        self.allow_file_drop = allow;
        self
    }

    #[must_use]
    pub const fn blocks_unfocused_keys(mut self, blocks: bool) -> Self {
        self.blocks_unfocused_keys = blocks;
        self
    }

    #[must_use]
    pub const fn z_index(mut self, z: u16) -> Self {
        self.z_index = z;
        self
    }

    #[must_use]
    pub fn resolve_bounds(&self, viewport: Vec2) -> Rect {
        let w = viewport.x.max(0.0);
        let h = viewport.y.max(0.0);
        match self.mode {
            WindowContentOverlayMode::BelowTitleBar => {
                let top = self.title_bar_height.clamp(0.0, h);
                Rect::new(0.0, top, w, (h - top).max(0.0))
            }
            WindowContentOverlayMode::FullWindow => Rect::new(0.0, 0.0, w, h),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ActiveWindowContentOverlay {
    pub key: u64,
    pub mode: WindowContentOverlayMode,
    pub opaque_occludes_background: bool,
    pub bounds: Rect,
    pub escape_dismissible: bool,
    pub allow_file_drop: bool,
    pub blocks_unfocused_keys: bool,
    pub z_index: u16,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct OcclusionCullingStats {
    pub last_frame_workspace_skipped: bool,
    pub last_frame_workspace_pending: usize,
    pub last_frame_workspace_primitives: usize,
    pub workspace_build_count: u64,
    pub culled_frame_count: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowContentOverlayState {
    active: Option<ActiveWindowContentOverlay>,
    stats: OcclusionCullingStats,
}

impl WindowContentOverlayState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn begin_frame(&mut self) -> Option<u64> {
        let prev = self.active.take().map(|entry| entry.key);
        self.stats.last_frame_workspace_skipped = false;
        self.stats.last_frame_workspace_pending = 0;
        self.stats.last_frame_workspace_primitives = 0;
        prev
    }

    pub(crate) fn activate(&mut self, active: ActiveWindowContentOverlay) {
        self.active = Some(active);
    }

    pub fn clear(&mut self) {
        self.active = None;
    }

    #[must_use]
    pub const fn active(&self) -> Option<&ActiveWindowContentOverlay> {
        self.active.as_ref()
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active.is_some()
    }

    #[must_use]
    pub const fn is_occluding_background(&self) -> bool {
        match self.active {
            Some(ref entry) => entry.opaque_occludes_background,
            None => false,
        }
    }

    #[must_use]
    pub const fn active_freeze_scope_id(&self) -> Option<u64> {
        if self.is_occluding_background() {
            Some(WINDOW_CONTENT_OVERLAY_FREEZE_SCOPE_ID)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn stats(&self) -> &OcclusionCullingStats {
        &self.stats
    }

    #[must_use]
    pub fn blocks_workspace_wheel(&self, pos: Vec2) -> bool {
        self.active.as_ref().is_some_and(|entry| {
            entry.opaque_occludes_background && entry.bounds.contains_point(pos)
        })
    }

    #[must_use]
    pub fn blocks_workspace_drag(&self, pos: Vec2) -> bool {
        self.active.as_ref().is_some_and(|entry| {
            entry.opaque_occludes_background && entry.bounds.contains_point(pos)
        })
    }

    #[must_use]
    pub const fn blocks_workspace_file_drop(&self) -> bool {
        match self.active {
            Some(ref entry) => entry.opaque_occludes_background && !entry.allow_file_drop,
            None => false,
        }
    }

    #[must_use]
    pub const fn blocks_workspace_key(&self) -> bool {
        self.is_occluding_background()
    }

    #[must_use]
    pub const fn blocks_unfocused_keys(&self) -> bool {
        match self.active {
            Some(ref active) => active.blocks_unfocused_keys,
            None => false,
        }
    }

    pub(crate) fn record_workspace_skipped(&mut self) {
        self.stats.last_frame_workspace_skipped = true;
        self.stats.last_frame_workspace_pending = 0;
        self.stats.last_frame_workspace_primitives = 0;
        self.stats.culled_frame_count = self.stats.culled_frame_count.saturating_add(1);
    }

    pub(crate) fn record_workspace_built(&mut self, pending_count: usize) {
        self.stats.last_frame_workspace_skipped = false;
        self.stats.last_frame_workspace_pending = self
            .stats
            .last_frame_workspace_pending
            .saturating_add(pending_count);
        self.stats.workspace_build_count = self.stats.workspace_build_count.saturating_add(1);
    }

    pub(crate) fn record_workspace_culled_post_build(&mut self) {
        self.stats.last_frame_workspace_skipped = true;
        self.stats.last_frame_workspace_pending = 0;
        self.stats.last_frame_workspace_primitives = 0;
        self.stats.culled_frame_count = self.stats.culled_frame_count.saturating_add(1);
    }

    pub(crate) fn set_last_frame_workspace_primitives(&mut self, count: usize) {
        self.stats.last_frame_workspace_primitives = count;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        WINDOW_CONTENT_OVERLAY_FREEZE_SCOPE_ID, WindowContentOverlayDesc, WindowContentOverlayState,
    };
    use crate::state_store::WidgetStateStore;
    use crate::{
        AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, Modifiers,
        ViewBuilder,
    };
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use unbound_abi::RawNodeDesc;
    use unbound_math::{Rect, Vec2};
    use unbound_theme::Token;
    use unbound_widgets::TITLE_BAR_HEIGHT;

    const WORKSPACE_CARD_KEY: u64 = 10_001;
    const OVERLAY_KEY: u64 = 20_001;
    const OVERLAY_BODY_KEY: u64 = 20_002;

    #[derive(Clone, Debug)]
    struct HarnessState {
        overlay: Option<WindowContentOverlayDesc>,
        two_step_order: bool,
        workspace_wheel_hits: u32,
        workspace_key_hits: u32,
        workspace_file_drop_hits: u32,
        dismissed_nodes: Vec<u64>,
    }

    struct OverlayHarnessApp {
        initial: HarnessState,
        workspace_build_counter: Rc<Cell<u32>>,
    }

    impl Application for OverlayHarnessApp {
        type State = HarnessState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            self.initial.clone()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Wheel { .. } => {
                    state.workspace_wheel_hits += 1;
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                AppEvent::Key { pressed: true, .. } => {
                    state.workspace_key_hits += 1;
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                AppEvent::FileDrop { .. } | AppEvent::FileHover { .. } => {
                    state.workspace_file_drop_hits += 1;
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                AppEvent::OverlayDismissed { node } => {
                    state.dismissed_nodes.push(node);
                    if state.overlay.is_some_and(|o| o.key == node) {
                        state.overlay = None;
                    }
                    EventOutcome::new(DirtyFlags::ALL)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            let counter = Rc::clone(&self.workspace_build_counter);
            let build_workspace = move |v: &mut ViewBuilder<'_>| {
                counter.set(counter.get() + 1);
                let card = RawNodeDesc::container()
                    .bounds(16.0, 48.0, 320.0, 200.0)
                    .fill(u32::from(Token::SURFACE.raw()));
                v.container(WORKSPACE_CARD_KEY, card, |_| {});
            };
            let build_overlay = |v: &mut ViewBuilder<'_>, bounds: Rect| {
                let body = RawNodeDesc::container()
                    .bounds(0.0, 0.0, bounds.width().max(1.0), bounds.height().max(1.0))
                    .fill(u32::from(Token::SURFACE_RAISED.raw()));
                v.container(OVERLAY_BODY_KEY, body, |_| {});
            };

            if state.two_step_order {
                view.workspace_content(build_workspace);
                if let Some(desc) = state.overlay {
                    let _ = view.window_content_overlay(desc, build_overlay);
                }
            } else if let Some(desc) = state.overlay {
                if desc.opaque_occludes_background {
                    let _ = view.window_content_overlay(desc, build_overlay);
                    view.workspace_content(build_workspace);
                } else {
                    view.workspace_content(build_workspace);
                    let _ = view.window_content_overlay(desc, build_overlay);
                }
            } else {
                view.workspace_content(build_workspace);
            }
        }
    }

    #[test]
    fn resolve_bounds_distinguishes_below_title_bar_and_full_window_modes() {
        let viewport = Vec2::new(1280.0, 720.0);
        let below = WindowContentOverlayDesc::new(OVERLAY_KEY).below_title_bar();
        assert_eq!(
            below.resolve_bounds(viewport),
            Rect::new(0.0, TITLE_BAR_HEIGHT, 1280.0, 720.0 - TITLE_BAR_HEIGHT)
        );

        let custom_below = WindowContentOverlayDesc::new(OVERLAY_KEY)
            .below_title_bar()
            .title_bar_height(40.0);
        assert_eq!(
            custom_below.resolve_bounds(viewport),
            Rect::new(0.0, 40.0, 1280.0, 680.0)
        );

        let full = WindowContentOverlayDesc::new(OVERLAY_KEY).full_window();
        assert_eq!(
            full.resolve_bounds(viewport),
            Rect::new(0.0, 0.0, 1280.0, 720.0)
        );
    }

    #[test]
    fn opaque_overlay_skips_workspace_layout_and_draw_submission_completely() {
        let build_counter = Rc::new(Cell::new(0));
        let desc = WindowContentOverlayDesc::new(OVERLAY_KEY)
            .below_title_bar()
            .opaque_occludes_background(true);
        let app = OverlayHarnessApp {
            initial: HarnessState {
                overlay: Some(desc),
                two_step_order: false,
                workspace_wheel_hits: 0,
                workspace_key_hits: 0,
                workspace_file_drop_hits: 0,
                dismissed_nodes: Vec::new(),
            },
            workspace_build_counter: Rc::clone(&build_counter),
        };
        let mut runtime = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
        let _ = runtime.frame(1.0 / 60.0);

        assert_eq!(build_counter.get(), 0);
        assert!(runtime.window_content_overlay().is_occluding_background());
        let stats = runtime.window_content_overlay().stats();
        assert!(stats.last_frame_workspace_skipped);
        assert_eq!(stats.last_frame_workspace_pending, 0);
        assert_eq!(stats.last_frame_workspace_primitives, 0);
        assert_eq!(stats.culled_frame_count, 1);

        let active = runtime
            .window_content_overlay()
            .active()
            .expect("active overlay should exist");
        assert_eq!(
            active.bounds,
            Rect::new(0.0, TITLE_BAR_HEIGHT, 1000.0, 600.0 - TITLE_BAR_HEIGHT)
        );
    }

    #[test]
    fn non_opaque_overlay_preserves_workspace_layout_and_draw_submission() {
        let build_counter = Rc::new(Cell::new(0));
        let desc = WindowContentOverlayDesc::new(OVERLAY_KEY)
            .full_window()
            .opaque_occludes_background(false);
        let app = OverlayHarnessApp {
            initial: HarnessState {
                overlay: Some(desc),
                two_step_order: false,
                workspace_wheel_hits: 0,
                workspace_key_hits: 0,
                workspace_file_drop_hits: 0,
                dismissed_nodes: Vec::new(),
            },
            workspace_build_counter: Rc::clone(&build_counter),
        };
        let mut runtime = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
        let _ = runtime.frame(1.0 / 60.0);

        assert_eq!(build_counter.get(), 1);
        assert!(runtime.window_content_overlay().is_active());
        assert!(!runtime.window_content_overlay().is_occluding_background());
        let stats = runtime.window_content_overlay().stats();
        assert!(!stats.last_frame_workspace_skipped);
        assert!(stats.last_frame_workspace_pending > 0);
        assert!(stats.last_frame_workspace_primitives > 0);

        let active = runtime
            .window_content_overlay()
            .active()
            .expect("active overlay should exist");
        assert_eq!(active.bounds, Rect::new(0.0, 0.0, 1000.0, 600.0));
    }

    #[test]
    fn two_step_post_declared_opaque_overlay_culls_workspace_pending_entries() {
        let build_counter = Rc::new(Cell::new(0));
        let desc = WindowContentOverlayDesc::new(OVERLAY_KEY)
            .full_window()
            .opaque_occludes_background(true);
        let app = OverlayHarnessApp {
            initial: HarnessState {
                overlay: Some(desc),
                two_step_order: true,
                workspace_wheel_hits: 0,
                workspace_key_hits: 0,
                workspace_file_drop_hits: 0,
                dismissed_nodes: Vec::new(),
            },
            workspace_build_counter: Rc::clone(&build_counter),
        };
        let mut runtime = AppRuntime::new(app, Vec2::new(960.0, 540.0));
        let _ = runtime.frame(1.0 / 60.0);

        let stats = runtime.window_content_overlay().stats();
        assert!(stats.last_frame_workspace_skipped);
        assert_eq!(stats.last_frame_workspace_pending, 0);
        assert_eq!(stats.last_frame_workspace_primitives, 0);
    }

    #[test]
    fn opaque_overlay_blocks_workspace_wheel_file_drop_and_unmapped_keys_until_escape() {
        let build_counter = Rc::new(Cell::new(0));
        let desc = WindowContentOverlayDesc::new(OVERLAY_KEY)
            .full_window()
            .opaque_occludes_background(true)
            .blocks_unfocused_keys(true);
        let app = OverlayHarnessApp {
            initial: HarnessState {
                overlay: Some(desc),
                two_step_order: false,
                workspace_wheel_hits: 0,
                workspace_key_hits: 0,
                workspace_file_drop_hits: 0,
                dismissed_nodes: Vec::new(),
            },
            workspace_build_counter: Rc::clone(&build_counter),
        };
        let mut runtime = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
        let _ = runtime.frame(1.0 / 60.0);

        let _ = runtime.wheel(Vec2::new(500.0, 300.0), Vec2::new(0.0, -3.0));
        let _ = runtime.file_hover(vec![PathBuf::from("sample.png")]);
        let _ = runtime.file_drop(vec![PathBuf::from("sample.png")]);
        let _ = runtime.key(AppKey::Character('k'), true, Modifiers::default());
        assert_eq!(runtime.state().workspace_wheel_hits, 0);
        assert_eq!(runtime.state().workspace_file_drop_hits, 0);
        assert_eq!(runtime.state().workspace_key_hits, 0);

        let _ = runtime.key(AppKey::Escape, true, Modifiers::default());
        assert_eq!(runtime.state().dismissed_nodes, vec![OVERLAY_KEY]);
        let _ = runtime.frame(1.0 / 60.0);
        assert!(!runtime.window_content_overlay().is_active());
        assert_eq!(build_counter.get(), 1);

        let _ = runtime.wheel(Vec2::new(500.0, 300.0), Vec2::new(0.0, -3.0));
        let _ = runtime.file_drop(vec![PathBuf::from("sample.png")]);
        let _ = runtime.key(AppKey::Character('k'), true, Modifiers::default());
        assert_eq!(runtime.state().workspace_wheel_hits, 1);
        assert_eq!(runtime.state().workspace_file_drop_hits, 1);
        assert_eq!(runtime.state().workspace_key_hits, 1);
    }

    #[test]
    fn active_freeze_scope_id_tracks_opaque_occlusion_and_coexists_with_tab_freeze() {
        let mut overlay = WindowContentOverlayState::new();
        assert_eq!(overlay.active_freeze_scope_id(), None);

        let non_opaque = WindowContentOverlayDesc::new(OVERLAY_KEY)
            .full_window()
            .opaque_occludes_background(false);
        overlay.activate(super::ActiveWindowContentOverlay {
            key: non_opaque.key,
            mode: non_opaque.mode,
            opaque_occludes_background: non_opaque.opaque_occludes_background,
            bounds: non_opaque.resolve_bounds(Vec2::new(800.0, 600.0)),
            escape_dismissible: non_opaque.escape_dismissible,
            allow_file_drop: non_opaque.allow_file_drop,
            blocks_unfocused_keys: non_opaque.blocks_unfocused_keys,
            z_index: non_opaque.z_index,
        });
        assert_eq!(overlay.active_freeze_scope_id(), None);

        let opaque = WindowContentOverlayDesc::new(OVERLAY_KEY)
            .below_title_bar()
            .opaque_occludes_background(true);
        overlay.activate(super::ActiveWindowContentOverlay {
            key: opaque.key,
            mode: opaque.mode,
            opaque_occludes_background: opaque.opaque_occludes_background,
            bounds: opaque.resolve_bounds(Vec2::new(800.0, 600.0)),
            escape_dismissible: opaque.escape_dismissible,
            allow_file_drop: opaque.allow_file_drop,
            blocks_unfocused_keys: opaque.blocks_unfocused_keys,
            z_index: opaque.z_index,
        });
        assert_eq!(
            overlay.active_freeze_scope_id(),
            Some(WINDOW_CONTENT_OVERLAY_FREEZE_SCOPE_ID)
        );

        const BACKGROUND_TAB_SCOPE: u64 = 777;
        const BACKGROUND_TAB_KEY: u64 = 7771;
        const ACTIVE_WORKSPACE_KEY: u64 = 8881;

        let mut store = WidgetStateStore::new();
        store.begin_frame();
        store.with_scope(BACKGROUND_TAB_SCOPE, |s| {
            *s.use_state::<u32>(BACKGROUND_TAB_KEY) = 123;
        });
        let _ = store.end_frame_with_occlusion(false);

        store.begin_frame();
        store.freeze_scope(BACKGROUND_TAB_SCOPE);
        *store.use_state::<u32>(ACTIVE_WORKSPACE_KEY) = 456;
        let _ = store.end_frame_with_occlusion(false);

        store.begin_frame();
        let occluding = overlay.active_freeze_scope_id().is_some();
        let c_occ = store.end_frame_with_occlusion(occluding);
        assert!(c_occ.unmounted.is_empty());
        assert!(store.is_scope_frozen(WINDOW_CONTENT_OVERLAY_FREEZE_SCOPE_ID));
        assert!(store.is_scope_frozen(BACKGROUND_TAB_SCOPE));

        overlay.clear();
        assert_eq!(overlay.active_freeze_scope_id(), None);
        store.begin_frame();
        assert_eq!(*store.use_state::<u32>(ACTIVE_WORKSPACE_KEY), 456);
        let c_restore = store.end_frame_with_occlusion(overlay.is_occluding_background());
        assert!(c_restore.is_empty());
        assert!(!store.is_scope_frozen(WINDOW_CONTENT_OVERLAY_FREEZE_SCOPE_ID));
        assert!(store.is_scope_frozen(BACKGROUND_TAB_SCOPE));
        assert_eq!(store.get::<u32>(BACKGROUND_TAB_KEY), Some(&123));
    }

    #[test]
    fn window_content_overlay_z_base_is_single_source_and_registered_in_overlay_stack() {
        assert_eq!(
            super::WINDOW_CONTENT_OVERLAY_Z_BASE,
            unbound_widgets::WORKSPACE_Z_WINDOW_CONTENT_OVERLAY
        );
        assert_eq!(
            super::WINDOW_CONTENT_OVERLAY_Z_BASE,
            unbound_abi::LayerTier::PAGE_CHROME_BASE
                + unbound_widgets::WORKSPACE_Z_WINDOW_CONTENT_OVERLAY_OFFSET
        );
        assert_eq!(
            unbound_abi::LayerTier::classify(super::WINDOW_CONTENT_OVERLAY_Z_BASE),
            unbound_abi::LayerTier::PageChrome
        );
        assert!(
            !(1000..=1023).contains(&super::WINDOW_CONTENT_OVERLAY_Z_BASE),
            "WINDOW_CONTENT_OVERLAY_Z_BASE must not stay in sentinel gap 1000..=1023"
        );

        let build_counter = Rc::new(Cell::new(0));
        let app = OverlayHarnessApp {
            initial: HarnessState {
                overlay: Some(WindowContentOverlayDesc::new(OVERLAY_KEY).below_title_bar()),
                two_step_order: false,
                workspace_wheel_hits: 0,
                workspace_key_hits: 0,
                workspace_file_drop_hits: 0,
                dismissed_nodes: Vec::new(),
            },
            workspace_build_counter: Rc::clone(&build_counter),
        };
        let mut runtime = AppRuntime::new(app, Vec2::new(1000.0, 700.0));
        let _ = runtime.frame(1.0 / 60.0);

        let entry = runtime
            .overlays()
            .stack()
            .entries()
            .iter()
            .find(|e| e.node == OVERLAY_KEY)
            .expect("WindowContentOverlay must be registered in OverlayStack");
        assert_eq!(entry.kind, unbound_widgets::OverlayKind::WindowOverlay);
        assert_eq!(
            runtime.window_content_overlay().active().map(|a| a.z_index),
            Some(super::WINDOW_CONTENT_OVERLAY_Z_BASE)
        );
    }

    #[test]
    fn overlay_host_context_propagates_owner_scope_and_tooltip_state() {
        const CHILD_POPOVER_IN_WCO: u64 = 30_001;
        const MODAL_SCRIM_KEY: u64 = 40_001;
        const MODAL_DIALOG_KEY: u64 = 40_002;
        const CHILD_POPOVER_IN_MODAL: u64 = 40_003;
        const OUTER_TOOLTIP_KEY: u64 = 50_001;

        struct NestedHostApp {
            saw_tooltip_in_wco: Rc<Cell<bool>>,
            saw_tooltip_restored_after_wco: Rc<Cell<bool>>,
            saw_tooltip_in_modal: Rc<Cell<bool>>,
            saw_tooltip_restored_after_modal: Rc<Cell<bool>>,
            saw_owner_in_wco: Rc<Cell<Option<u64>>>,
            saw_owner_in_modal: Rc<Cell<Option<u64>>>,
        }

        impl Application for NestedHostApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
                let saw_tooltip_in_wco = Rc::clone(&self.saw_tooltip_in_wco);
                let saw_tooltip_restored_after_wco =
                    Rc::clone(&self.saw_tooltip_restored_after_wco);
                let saw_owner_in_wco = Rc::clone(&self.saw_owner_in_wco);
                let saw_tooltip_in_modal = Rc::clone(&self.saw_tooltip_in_modal);
                let saw_tooltip_restored_after_modal =
                    Rc::clone(&self.saw_tooltip_restored_after_modal);
                let saw_owner_in_modal = Rc::clone(&self.saw_owner_in_modal);

                let tooltip_entry = unbound_widgets::overlay::OverlayEntry::tooltip(
                    OUTER_TOOLTIP_KEY,
                    0,
                    Rect::new(0.0, 0.0, 200.0, 80.0),
                );
                let _ = view.overlay_layer(OUTER_TOOLTIP_KEY, tooltip_entry, |vb| {
                    let wco_desc = WindowContentOverlayDesc::new(OVERLAY_KEY)
                        .below_title_bar()
                        .opaque_occludes_background(false);
                    let _ = vb.window_content_overlay(wco_desc, |wco, _bounds| {
                        saw_tooltip_in_wco.set(wco.in_tooltip_overlay);
                        saw_owner_in_wco.set(wco.current_owner_scope());
                        let child_entry = unbound_widgets::overlay::OverlayEntry::popover(
                            CHILD_POPOVER_IN_WCO,
                            unbound_widgets::overlay::OverlayAnchor::SelfKey,
                            Rect::new(20.0, 60.0, 160.0, 80.0),
                        );
                        let _ = wco.overlay_layer(CHILD_POPOVER_IN_WCO, child_entry, |_| {});
                    });
                    saw_tooltip_restored_after_wco.set(vb.in_tooltip_overlay);

                    let _ = vb.modal_scrim(MODAL_SCRIM_KEY, MODAL_DIALOG_KEY, 320.0, 200.0, |m| {
                        saw_tooltip_in_modal.set(m.in_tooltip_overlay);
                        saw_owner_in_modal.set(m.current_owner_scope());
                        let child_entry = unbound_widgets::overlay::OverlayEntry::popover(
                            CHILD_POPOVER_IN_MODAL,
                            unbound_widgets::overlay::OverlayAnchor::SelfKey,
                            Rect::new(40.0, 80.0, 160.0, 80.0),
                        );
                        let _ = m.overlay_layer(CHILD_POPOVER_IN_MODAL, child_entry, |_| {});
                    });
                    saw_tooltip_restored_after_modal.set(vb.in_tooltip_overlay);
                });
            }
        }

        let app = NestedHostApp {
            saw_tooltip_in_wco: Rc::new(Cell::new(false)),
            saw_tooltip_restored_after_wco: Rc::new(Cell::new(false)),
            saw_tooltip_in_modal: Rc::new(Cell::new(false)),
            saw_tooltip_restored_after_modal: Rc::new(Cell::new(false)),
            saw_owner_in_wco: Rc::new(Cell::new(None)),
            saw_owner_in_modal: Rc::new(Cell::new(None)),
        };
        let saw_tooltip_in_wco = Rc::clone(&app.saw_tooltip_in_wco);
        let saw_tooltip_restored_after_wco = Rc::clone(&app.saw_tooltip_restored_after_wco);
        let saw_tooltip_in_modal = Rc::clone(&app.saw_tooltip_in_modal);
        let saw_tooltip_restored_after_modal = Rc::clone(&app.saw_tooltip_restored_after_modal);
        let saw_owner_in_wco = Rc::clone(&app.saw_owner_in_wco);
        let saw_owner_in_modal = Rc::clone(&app.saw_owner_in_modal);

        let mut runtime = AppRuntime::new(app, Vec2::new(1000.0, 700.0));
        let _ = runtime.frame(1.0 / 60.0);

        assert!(saw_tooltip_in_wco.get());
        assert!(saw_tooltip_restored_after_wco.get());
        assert!(saw_tooltip_in_modal.get());
        assert!(saw_tooltip_restored_after_modal.get());
        assert_eq!(saw_owner_in_wco.get(), Some(OVERLAY_KEY));
        assert_eq!(saw_owner_in_modal.get(), Some(MODAL_SCRIM_KEY));

        let entries = runtime.overlays().stack().entries();
        let wco_child = entries
            .iter()
            .find(|e| e.node == CHILD_POPOVER_IN_WCO)
            .expect("popover inside window_content_overlay must be registered");
        assert_eq!(wco_child.parent_overlay, Some(OVERLAY_KEY));

        let modal_child = entries
            .iter()
            .find(|e| e.node == CHILD_POPOVER_IN_MODAL)
            .expect("popover inside modal_scrim must be registered");
        assert_eq!(modal_child.parent_overlay, Some(MODAL_SCRIM_KEY));
    }
}
