use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DEFAULT_RESIZABLE_BREATHING_ROOM, DirtyFlags,
    EventOutcome, FlyoutAvoidanceConfig, FlyoutDesc, FlyoutPadding, FlyoutScrollBody, FlyoutSizing,
    PopupMaxSizePolicy, ResizableSpec, ResizeEdges, UiStateScope, ViewBuilder, WindowCommand,
    collect_backdrops,
};
use unbound_input::{CursorKind, PointerButton};
use unbound_math::{Rect, Vec2};
use unbound_theme::SurfaceStyle;
use unbound_widgets::avoidance::{AvoidanceShrinkAxes, ExclusionZone};
use unbound_widgets::{PersistKey, Placement, ScrollPersistence};

const ANCHOR_KEY: u64 = 51_001;
const FLYOUT_KEY: u64 = 52_001;
const PERSIST_KEY_NAME: &str = "popup/test/flyout-resize";

#[derive(Clone)]
enum FlyoutBodyMode {
    SingleBox(f32),
    WrappedParagraph(String),
    VirtualFixedRow {
        row_height: f32,
        total_rows: usize,
        header_height: f32,
        footer_height: f32,
    },
}

#[derive(Clone)]
struct FlyoutResizeState {
    open: bool,
    floating_rect: Option<Rect>,
    anchor_rect: Rect,
    placement: Placement,
    sizing: FlyoutSizing,
    resizable: ResizableSpec,
    prefer_native_popup: bool,
    avoidance: Option<FlyoutAvoidanceConfig>,
    exclusion_zone: Option<ExclusionZone>,
    body_mode: FlyoutBodyMode,
    dismissed: Vec<u64>,
    clicks: Vec<u64>,
}

impl Default for FlyoutResizeState {
    fn default() -> Self {
        Self {
            open: true,
            floating_rect: None,
            anchor_rect: Rect::new(820.0, 680.0, 100.0, 32.0),
            placement: Placement::TopEnd,
            sizing: FlyoutSizing::fixed(260.0, 180.0),
            resizable: ResizableSpec::new(UiStateScope::Session("flyout-resize-test".to_owned()))
                .with_edges(ResizeEdges::AutoFromPlacement)
                .with_min_size(Vec2::new(180.0, 120.0))
                .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(640.0, 520.0))),
            prefer_native_popup: false,
            avoidance: None,
            exclusion_zone: None,
            body_mode: FlyoutBodyMode::SingleBox(80.0),
            dismissed: Vec::new(),
            clicks: Vec::new(),
        }
    }
}

struct FlyoutResizeApp;

impl Application for FlyoutResizeApp {
    type State = FlyoutResizeState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        Self::State::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::OverlayDismissed { node } => {
                state.dismissed.push(node);
                if node == FLYOUT_KEY {
                    state.open = false;
                }
                EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
            }
            AppEvent::Click { node, .. } => {
                state.clicks.push(node);
                EventOutcome::default()
            }
            _ => EventOutcome::default(),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        if let Some(zone) = state.exclusion_zone {
            ui.register_avoidance_exclusion_zone(zone);
        }

        let anchor_desc = RawNodeDesc::container().absolute().bounds(
            state.anchor_rect.origin.x,
            state.anchor_rect.origin.y,
            state.anchor_rect.width(),
            state.anchor_rect.height(),
        );
        ui.container(ANCHOR_KEY, anchor_desc, |_| {});

        if !state.open {
            return;
        }

        let scroll_body = match state.body_mode {
            FlyoutBodyMode::VirtualFixedRow {
                row_height,
                total_rows,
                ..
            } => FlyoutScrollBody::virtual_fixed_row(
                row_height,
                total_rows,
                ScrollPersistence::Ephemeral,
            ),
            _ => FlyoutScrollBody::scrollable(ScrollPersistence::Ephemeral),
        };
        let mut desc = if let Some(desired_rect) = state.floating_rect {
            FlyoutDesc::floating(desired_rect.origin, desired_rect.width())
        } else {
            FlyoutDesc::anchored(ANCHOR_KEY, state.placement)
        }
        .with_sizing(state.sizing)
        .with_padding(FlyoutPadding::Comfortable)
        .with_scroll(scroll_body)
        .with_prefer_native_popup(state.prefer_native_popup)
        .with_resizable(state.resizable.clone());

        if let Some(ref avoid) = state.avoidance {
            desc = desc.with_avoidance(avoid.clone());
        }

        ui.flyout(FLYOUT_KEY, desc, |slots| match &state.body_mode {
            FlyoutBodyMode::SingleBox(h) => {
                slots.body(|body| {
                    body.container(
                        53_001,
                        RawNodeDesc::container()
                            .width(Dim::percent(100.0))
                            .height(Dim::px(*h)),
                        |_| {},
                    );
                });
            }
            FlyoutBodyMode::WrappedParagraph(text) => {
                slots.body(|body| {
                    body.text_primary_wrap(53_002, text, unbound_text::TextStyle::sized(14.0));
                });
            }
            FlyoutBodyMode::VirtualFixedRow {
                row_height,
                header_height,
                footer_height,
                ..
            } => {
                let row_h = *row_height;
                let hdr_h = *header_height;
                let ftr_h = *footer_height;
                slots.header(|hdr| {
                    hdr.container(
                        53_010,
                        RawNodeDesc::container()
                            .width(Dim::percent(100.0))
                            .height(Dim::px(hdr_h)),
                        |_| {},
                    );
                });
                slots.body_virtual(|body, window| {
                    for row in window.visible_range() {
                        body.container(
                            53_100 + row as u64,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(row_h)),
                            |_| {},
                        );
                    }
                });
                slots.footer(|ftr| {
                    ftr.container(
                        53_020,
                        RawNodeDesc::container()
                            .width(Dim::percent(100.0))
                            .height(Dim::px(ftr_h)),
                        |_| {},
                    );
                });
            }
        });
    }
}

fn flyout_bounds(runtime: &AppRuntime<FlyoutResizeApp>) -> Rect {
    runtime
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_KEY)
        .map(|e| e.bounds)
        .expect("flyout should be open in overlay stack")
}

fn drag_between(runtime: &mut AppRuntime<FlyoutResizeApp>, start: Vec2, end: Vec2) {
    runtime.pointer_move(start);
    let _ = runtime.frame(0.016);
    runtime.pointer_down(start, PointerButton::Left);
    let _ = runtime.frame(0.016);
    let mid = Vec2::new((start.x + end.x) * 0.5, (start.y + end.y) * 0.5);
    runtime.pointer_move(mid);
    let _ = runtime.frame(0.016);
    runtime.pointer_move(end);
    let _ = runtime.frame(0.016);
    runtime.pointer_up(end, PointerButton::Left);
    let _ = runtime.frame(0.016);
}

#[test]
fn anchored_top_end_auto_edges_invert_delta_lock_anchor_and_protect_light_dismiss() {
    let mut runtime = AppRuntime::new(FlyoutResizeApp, Vec2::new(1000.0, 800.0));
    let _ = runtime.frame(0.016);

    let initial = flyout_bounds(&runtime);
    assert!((initial.width() - 260.0).abs() < 1.0, "initial={initial:?}");
    assert!(
        (initial.height() - 180.0).abs() < 1.0,
        "initial={initial:?}"
    );
    let initial_right = initial.max().x;
    let initial_bottom = initial.max().y;

    let left_edge = Vec2::new(initial.origin.x + 2.0, initial.origin.y + 90.0);
    runtime.pointer_move(left_edge);
    assert_eq!(runtime.context().cursor, CursorKind::ResizeEastWest);

    let top_edge = Vec2::new(initial.origin.x + 130.0, initial.origin.y + 2.0);
    runtime.pointer_move(top_edge);
    assert_eq!(runtime.context().cursor, CursorKind::ResizeNorthSouth);

    let top_left_corner = Vec2::new(initial.origin.x + 4.0, initial.origin.y + 4.0);
    runtime.pointer_move(top_left_corner);
    assert_eq!(
        runtime.context().cursor,
        CursorKind::ResizeNorthWestSouthEast
    );

    let right_edge = Vec2::new(initial.max().x - 2.0, initial.origin.y + 90.0);
    runtime.pointer_move(right_edge);
    assert_eq!(
        runtime.context().cursor,
        CursorKind::Default,
        "locked right edge on TopEnd must not expose resize cursor"
    );

    let bottom_edge = Vec2::new(initial.origin.x + 130.0, initial.max().y - 2.0);
    runtime.pointer_move(bottom_edge);
    assert_eq!(
        runtime.context().cursor,
        CursorKind::Default,
        "locked bottom edge on TopEnd must not expose resize cursor"
    );

    drag_between(
        &mut runtime,
        left_edge,
        Vec2::new(left_edge.x - 80.0, left_edge.y),
    );
    assert!(runtime.state().open, "left-edge drag must not dismiss");
    assert!(runtime.state().dismissed.is_empty());
    let after_left = flyout_bounds(&runtime);
    assert!(
        (after_left.width() - 340.0).abs() < 1.5,
        "expected width ~340, got {after_left:?}"
    );
    assert!(
        (after_left.max().x - initial_right).abs() < 1.0,
        "right edge must stay anchored: initial={initial_right}, after={}",
        after_left.max().x
    );
    assert!(
        (after_left.max().y - initial_bottom).abs() < 1.0,
        "bottom edge must stay anchored: initial={initial_bottom}, after={}",
        after_left.max().y
    );

    let top_after_left = Vec2::new(after_left.origin.x + 160.0, after_left.origin.y + 2.0);
    drag_between(
        &mut runtime,
        top_after_left,
        Vec2::new(top_after_left.x, top_after_left.y - 60.0),
    );
    assert!(runtime.state().open);
    let after_top = flyout_bounds(&runtime);
    assert!(
        (after_top.height() - 240.0).abs() < 1.5,
        "expected height ~240, got {after_top:?}"
    );
    assert!((after_top.max().x - initial_right).abs() < 1.0);
    assert!((after_top.max().y - initial_bottom).abs() < 1.0);

    let corner_start = Vec2::new(after_top.origin.x + 4.0, after_top.origin.y + 4.0);
    drag_between(
        &mut runtime,
        corner_start,
        Vec2::new(corner_start.x - 40.0, corner_start.y - 50.0),
    );
    assert!(runtime.state().open);
    let after_corner = flyout_bounds(&runtime);
    assert!(
        (after_corner.width() - 380.0).abs() < 1.5,
        "expected width ~380, got {after_corner:?}"
    );
    assert!(
        (after_corner.height() - 290.0).abs() < 1.5,
        "expected height ~290, got {after_corner:?}"
    );
    assert!((after_corner.max().x - initial_right).abs() < 1.0);
    assert!((after_corner.max().y - initial_bottom).abs() < 1.0);

    let locked_right = Vec2::new(after_corner.max().x - 2.0, after_corner.origin.y + 120.0);
    drag_between(
        &mut runtime,
        locked_right,
        Vec2::new(locked_right.x + 60.0, locked_right.y),
    );
    assert!(runtime.state().open);
    let after_locked = flyout_bounds(&runtime);
    assert!((after_locked.width() - after_corner.width()).abs() < 1.0);
}

#[test]
fn floating_flyout_supports_all_eight_single_edge_directions_and_ephemeral_cleanup() {
    let mut runtime = AppRuntime::new(FlyoutResizeApp, Vec2::new(1000.0, 800.0));
    {
        let st = runtime.state_mut();
        st.floating_rect = Some(Rect::new(220.0, 180.0, 280.0, 200.0));
        st.sizing = FlyoutSizing::fixed(280.0, 200.0);
        st.resizable = ResizableSpec::new(UiStateScope::Ephemeral)
            .with_edges(ResizeEdges::AutoFromPlacement)
            .with_min_size(Vec2::new(180.0, 120.0))
            .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(600.0, 500.0)));
    }
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let r0 = flyout_bounds(&runtime);
    let probes = [
        (
            Vec2::new(r0.origin.x + 140.0, r0.origin.y + 2.0),
            CursorKind::ResizeNorthSouth,
        ),
        (
            Vec2::new(r0.origin.x + 140.0, r0.max().y - 2.0),
            CursorKind::ResizeNorthSouth,
        ),
        (
            Vec2::new(r0.origin.x + 2.0, r0.origin.y + 100.0),
            CursorKind::ResizeEastWest,
        ),
        (
            Vec2::new(r0.max().x - 2.0, r0.origin.y + 100.0),
            CursorKind::ResizeEastWest,
        ),
        (
            Vec2::new(r0.origin.x + 4.0, r0.origin.y + 4.0),
            CursorKind::ResizeNorthWestSouthEast,
        ),
        (
            Vec2::new(r0.max().x - 4.0, r0.origin.y + 4.0),
            CursorKind::ResizeNorthEastSouthWest,
        ),
        (
            Vec2::new(r0.origin.x + 4.0, r0.max().y - 4.0),
            CursorKind::ResizeNorthEastSouthWest,
        ),
        (
            Vec2::new(r0.max().x - 4.0, r0.max().y - 4.0),
            CursorKind::ResizeNorthWestSouthEast,
        ),
    ];
    for (pt, expected_cursor) in probes {
        runtime.pointer_move(pt);
        assert_eq!(
            runtime.context().cursor,
            expected_cursor,
            "floating handle at {pt:?} should expose {expected_cursor:?}"
        );
    }

    let br = Vec2::new(r0.max().x - 4.0, r0.max().y - 4.0);
    drag_between(&mut runtime, br, Vec2::new(br.x + 70.0, br.y + 50.0));
    let r1 = flyout_bounds(&runtime);
    assert!((r1.width() - 350.0).abs() < 1.5, "r1={r1:?}");
    assert!((r1.height() - 250.0).abs() < 1.5, "r1={r1:?}");

    let tl = Vec2::new(r1.origin.x + 4.0, r1.origin.y + 4.0);
    drag_between(&mut runtime, tl, Vec2::new(tl.x - 30.0, tl.y - 20.0));
    let r2 = flyout_bounds(&runtime);
    assert!((r2.width() - 380.0).abs() < 1.5, "r2={r2:?}");
    assert!((r2.height() - 270.0).abs() < 1.5, "r2={r2:?}");

    runtime.state_mut().open = false;
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    runtime.state_mut().open = true;
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    let reopened = flyout_bounds(&runtime);
    assert!(
        (reopened.width() - 280.0).abs() < 1.5,
        "reopened={reopened:?}"
    );
    assert!(
        (reopened.height() - 200.0).abs() < 1.5,
        "reopened={reopened:?}"
    );
}

#[test]
fn drag_locks_resize_cursor_degrades_backdrop_suppresses_native_popup_and_isolates_preview_commit()
{
    let persist_key = PersistKey::new(PERSIST_KEY_NAME);
    let mut runtime = AppRuntime::new(FlyoutResizeApp, Vec2::new(1000.0, 800.0));
    runtime
        .context_mut()
        .set_surface_style(SurfaceStyle::Acrylic);
    {
        let st = runtime.state_mut();
        st.prefer_native_popup = true;
        st.resizable = ResizableSpec::new(UiStateScope::Persistent(persist_key.clone()))
            .with_edges(ResizeEdges::AutoFromPlacement)
            .with_min_size(Vec2::new(180.0, 120.0))
            .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(640.0, 520.0)));
    }
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    let _ = runtime.drain_window_commands();

    let idle_backdrops = collect_backdrops(&runtime.scene().backdrops, 1.0);
    assert!(
        !idle_backdrops.is_empty(),
        "idle Acrylic flyout should emit backdrop pass"
    );

    let initial = flyout_bounds(&runtime);
    let left_edge = Vec2::new(initial.origin.x + 2.0, initial.origin.y + 90.0);

    runtime.pointer_move(left_edge);
    runtime.pointer_down(left_edge, PointerButton::Left);
    let _ = runtime.frame(0.016);

    assert!(runtime.is_popup_resizing());
    assert!(runtime.is_popup_resizing_node(FLYOUT_KEY));
    assert!(runtime.is_native_popup_sync_suppressed());

    let far_out = Vec2::new(left_edge.x - 100.0, 10.0);
    runtime.pointer_move(far_out);
    assert_eq!(runtime.context().cursor, CursorKind::ResizeEastWest);
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.context().cursor, CursorKind::ResizeEastWest);

    let dragging_backdrops = collect_backdrops(&runtime.scene().backdrops, 1.0);
    assert!(
        dragging_backdrops.is_empty(),
        "dragging flyout must degrade Acrylic to Translucent (0 backdrop passes), got {}",
        dragging_backdrops.len()
    );

    let drag_cmds = runtime.drain_window_commands();
    assert!(
        !drag_cmds
            .iter()
            .any(|cmd| matches!(cmd, WindowCommand::SyncNativePopup { .. })),
        "SyncNativePopup must be suppressed during resize drag: {drag_cmds:?}"
    );

    assert!(!runtime.is_persisted_popup_sizes_dirty());
    assert!(
        !runtime
            .export_persisted_ui_state()
            .popup_sizes
            .contains_key(&persist_key)
    );
    let preview_bounds = flyout_bounds(&runtime);
    assert!(
        (preview_bounds.width() - 360.0).abs() < 1.5,
        "preview_bounds={preview_bounds:?}"
    );

    runtime.pointer_up(far_out, PointerButton::Left);
    let _ = runtime.frame(0.016);

    assert!(!runtime.is_popup_resizing());
    assert!(!runtime.is_native_popup_sync_suppressed());
    assert!(runtime.is_persisted_popup_sizes_dirty());
    let exported = runtime.export_persisted_ui_state();
    let saved = exported
        .popup_sizes
        .get(&persist_key)
        .expect("committed size must be exported in PersistedUiStateSnapshot");
    assert!(
        saved.width.is_some_and(|w| (w - 360.0).abs() < 1.5),
        "saved={saved:?}"
    );
    assert_eq!(
        saved.height, None,
        "single-edge horizontal drag must leave height adaptive: {saved:?}"
    );

    let post_backdrops = collect_backdrops(&runtime.scene().backdrops, 1.0);
    assert!(
        !post_backdrops.is_empty(),
        "Acrylic backdrop must restore after drag release"
    );
}

#[test]
fn viewport_shrink_clamps_effective_size_without_polluting_desired_size() {
    let persist_key = PersistKey::new("popup/test/viewport-clamp");
    let mut runtime = AppRuntime::new(FlyoutResizeApp, Vec2::new(1000.0, 800.0));
    let spec = ResizableSpec::new(UiStateScope::Persistent(persist_key.clone()))
        .with_edges(ResizeEdges::AutoFromPlacement)
        .with_min_size(Vec2::new(180.0, 120.0))
        .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(700.0, 600.0)));
    runtime.state_mut().resizable = spec.clone();
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let initial = flyout_bounds(&runtime);
    let tl = Vec2::new(initial.origin.x + 4.0, initial.origin.y + 4.0);
    drag_between(&mut runtime, tl, Vec2::new(tl.x - 260.0, tl.y - 180.0));
    let committed = flyout_bounds(&runtime);
    assert!(
        (committed.width() - 520.0).abs() < 1.5,
        "committed={committed:?}"
    );
    assert!(
        (committed.height() - 360.0).abs() < 1.5,
        "committed={committed:?}"
    );

    runtime.resize(Vec2::new(400.0, 300.0));
    runtime.state_mut().anchor_rect = Rect::new(280.0, 250.0, 100.0, 32.0);
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let shrunk = flyout_bounds(&runtime);
    assert!(
        shrunk.width() <= 400.0 - 16.0 + 0.5 && shrunk.height() <= 300.0 - 16.0 + 0.5,
        "effective size must stay within viewport - 2*safe_margin: {shrunk:?}"
    );
    let desired_during_shrink = runtime
        .resolve_popup_desired_size(FLYOUT_KEY, &spec)
        .expect("desired_size must persist during shrink");
    assert!(
        desired_during_shrink
            .width
            .is_some_and(|w| (w - 520.0).abs() < 1.5)
            && desired_during_shrink
                .height
                .is_some_and(|h| (h - 360.0).abs() < 1.5),
        "desired_size must not be polluted by viewport shrink: {desired_during_shrink:?}"
    );

    runtime.resize(Vec2::new(1000.0, 800.0));
    runtime.state_mut().anchor_rect = Rect::new(820.0, 680.0, 100.0, 32.0);
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    let restored = flyout_bounds(&runtime);
    assert!(
        (restored.width() - 520.0).abs() < 1.5 && (restored.height() - 360.0).abs() < 1.5,
        "restored bounds should match saved desired_size: {restored:?}"
    );
}

#[test]
fn avoidance_shrink_clamps_effective_size_without_polluting_desired_size() {
    let persist_key = PersistKey::new("popup/test/avoidance-clamp");
    let mut runtime = AppRuntime::new(FlyoutResizeApp, Vec2::new(800.0, 600.0));
    let spec = ResizableSpec::new(UiStateScope::Persistent(persist_key))
        .with_edges(ResizeEdges::AutoFromPlacement)
        .with_min_size(Vec2::new(180.0, 120.0))
        .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(640.0, 500.0)));
    {
        let st = runtime.state_mut();
        st.floating_rect = Some(Rect::new(40.0, 40.0, 260.0, 180.0));
        st.sizing = FlyoutSizing::fixed(260.0, 180.0);
        st.resizable = spec.clone();
        st.avoidance = Some(FlyoutAvoidanceConfig {
            shrink_axes: AvoidanceShrinkAxes::Both,
            ..FlyoutAvoidanceConfig::default()
        });
    }
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let initial = flyout_bounds(&runtime);
    let br = Vec2::new(initial.max().x - 4.0, initial.max().y - 4.0);
    drag_between(&mut runtime, br, Vec2::new(br.x + 160.0, br.y + 140.0));
    for _ in 0..20 {
        let _ = runtime.frame(0.05);
    }
    let committed = flyout_bounds(&runtime);
    assert!(
        (committed.width() - 420.0).abs() < 1.5,
        "committed={committed:?}"
    );
    assert!(
        (committed.height() - 320.0).abs() < 1.5,
        "committed={committed:?}"
    );

    runtime.state_mut().exclusion_zone =
        Some(ExclusionZone::new(Rect::new(0.0, 260.0, 800.0, 340.0)).with_gap(8.0));
    runtime.invalidate();
    for _ in 0..20 {
        let _ = runtime.frame(0.05);
    }
    let squeezed = flyout_bounds(&runtime);
    assert!(
        squeezed.max().y <= 260.0 + 0.5,
        "avoidance must keep effective flyout above exclusion zone: {squeezed:?}"
    );
    assert!(
        squeezed.height() < 300.0,
        "avoidance should shrink effective height: {squeezed:?}"
    );

    let desired = runtime
        .resolve_popup_desired_size(FLYOUT_KEY, &spec)
        .expect("desired_size must remain intact");
    assert!(
        desired.width.is_some_and(|w| (w - 420.0).abs() < 1.5)
            && desired.height.is_some_and(|h| (h - 320.0).abs() < 1.5),
        "desired={desired:?}"
    );

    runtime.state_mut().exclusion_zone = None;
    runtime.invalidate();
    for _ in 0..20 {
        let _ = runtime.frame(0.05);
    }
    let restored = flyout_bounds(&runtime);
    assert!(
        (restored.width() - 420.0).abs() < 1.5 && (restored.height() - 320.0).abs() < 1.5,
        "restored={restored:?}"
    );
}

#[test]
fn double_click_handle_resets_size_and_marks_persistent_dirty_respecting_disable_flag() {
    let persist_key = PersistKey::new("popup/test/double-click-reset");
    let mut runtime = AppRuntime::new(FlyoutResizeApp, Vec2::new(1000.0, 800.0));
    let spec = ResizableSpec::new(UiStateScope::Persistent(persist_key.clone()))
        .with_edges(ResizeEdges::AutoFromPlacement)
        .with_min_size(Vec2::new(180.0, 120.0))
        .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(640.0, 520.0)))
        .with_double_click_reset(true);
    runtime.state_mut().resizable = spec.clone();
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let initial = flyout_bounds(&runtime);
    let left_edge = Vec2::new(initial.origin.x + 2.0, initial.origin.y + 90.0);
    drag_between(
        &mut runtime,
        left_edge,
        Vec2::new(left_edge.x - 120.0, left_edge.y),
    );
    let enlarged = flyout_bounds(&runtime);
    assert!(
        (enlarged.width() - 380.0).abs() < 1.5,
        "enlarged={enlarged:?}"
    );
    assert!(runtime.take_persisted_popup_sizes_dirty());
    assert!(!runtime.is_persisted_popup_sizes_dirty());

    runtime.state_mut().resizable = spec.clone().with_double_click_reset(false);
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let enlarged_left = Vec2::new(enlarged.origin.x + 2.0, enlarged.origin.y + 90.0);
    runtime.pointer_move(enlarged_left);
    runtime.pointer_down(enlarged_left, PointerButton::Left);
    runtime.pointer_up(enlarged_left, PointerButton::Left);
    runtime.pointer_down(enlarged_left, PointerButton::Left);
    runtime.pointer_up(enlarged_left, PointerButton::Left);
    let _ = runtime.frame(0.016);
    assert!(
        (flyout_bounds(&runtime).width() - 380.0).abs() < 1.5,
        "double_click_reset=false must not reset"
    );
    assert!(!runtime.is_persisted_popup_sizes_dirty());

    runtime.state_mut().resizable = spec.clone();
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let _ = runtime.frame(1.0);
    let reset_pt = Vec2::new(enlarged.origin.x + 2.0, enlarged.origin.y + 90.0);
    runtime.pointer_move(reset_pt);
    runtime.pointer_down(reset_pt, PointerButton::Left);
    runtime.pointer_up(reset_pt, PointerButton::Left);
    runtime.pointer_down(reset_pt, PointerButton::Left);
    runtime.pointer_up(reset_pt, PointerButton::Left);
    let _ = runtime.frame(0.016);

    let reset_bounds = flyout_bounds(&runtime);
    assert!(
        (reset_bounds.width() - 260.0).abs() < 1.5,
        "expected reset width ~260, got {reset_bounds:?}"
    );
    assert!(
        runtime
            .resolve_popup_desired_size(FLYOUT_KEY, &spec)
            .is_none()
    );
    assert!(
        !runtime
            .export_persisted_ui_state()
            .popup_sizes
            .contains_key(&persist_key)
    );
    assert!(runtime.is_persisted_popup_sizes_dirty());
    assert!(
        runtime.state().open && runtime.state().dismissed.is_empty(),
        "double-click reset must not trigger Light-Dismiss"
    );
}

#[test]
fn unmounting_flyout_mid_resize_drag_cancels_session_and_clears_cursor_and_native_suppression() {
    let mut runtime = AppRuntime::new(FlyoutResizeApp, Vec2::new(1000.0, 800.0));
    let _ = runtime.frame(0.016);

    let initial = flyout_bounds(&runtime);
    let left_edge = Vec2::new(initial.origin.x + 2.0, initial.origin.y + 90.0);
    runtime.pointer_move(left_edge);
    runtime.pointer_down(left_edge, PointerButton::Left);
    runtime.pointer_move(Vec2::new(left_edge.x - 30.0, left_edge.y));
    let _ = runtime.frame(0.016);

    assert!(runtime.is_popup_resizing());
    assert!(runtime.is_native_popup_sync_suppressed());
    assert_eq!(runtime.context().cursor, CursorKind::ResizeEastWest);

    runtime.state_mut().open = false;
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    assert!(
        !runtime.is_popup_resizing(),
        "unmounting flyout mid-drag must cancel popup_resize_session"
    );
    assert!(
        !runtime.is_native_popup_sync_suppressed(),
        "unmounting flyout mid-drag must clear SyncNativePopup suppression"
    );
    assert_ne!(
        runtime.context().cursor,
        CursorKind::ResizeEastWest,
        "unmounting flyout mid-drag must release resize cursor override"
    );
}

#[test]
fn double_click_disabled_does_not_start_drag_session_on_flyout_handle() {
    let mut runtime = AppRuntime::new(FlyoutResizeApp, Vec2::new(1000.0, 800.0));
    let spec = ResizableSpec::new(UiStateScope::Session("flyout-dbl-disabled".to_owned()))
        .with_edges(ResizeEdges::AutoFromPlacement)
        .with_min_size(Vec2::new(180.0, 120.0))
        .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(640.0, 520.0)))
        .with_double_click_reset(false);
    runtime.state_mut().resizable = spec;
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let initial = flyout_bounds(&runtime);
    let left_edge = Vec2::new(initial.origin.x + 2.0, initial.origin.y + 90.0);
    runtime.pointer_move(left_edge);
    runtime.pointer_down(left_edge, PointerButton::Left);
    runtime.pointer_up(left_edge, PointerButton::Left);
    runtime.pointer_down(left_edge, PointerButton::Left);
    let _ = runtime.frame(0.016);

    assert!(
        !runtime.is_popup_resizing(),
        "double-click with double_click_reset=false must not start a resize drag session"
    );
    assert!(
        !runtime.is_native_popup_sync_suppressed(),
        "double-click with double_click_reset=false must not suppress native popup sync"
    );

    runtime.pointer_move(Vec2::new(left_edge.x - 80.0, left_edge.y));
    runtime.pointer_up(
        Vec2::new(left_edge.x - 80.0, left_edge.y),
        PointerButton::Left,
    );
    let _ = runtime.frame(0.016);
    let after = flyout_bounds(&runtime);
    assert!(
        (after.width() - initial.width()).abs() < 1.5,
        "double-click with double_click_reset=false must not resize: initial={initial:?}, after={after:?}"
    );
}

#[test]
fn avoidance_compressed_default_below_min_size_has_zero_jump_on_drag_and_returns_to_default() {
    let mut runtime = AppRuntime::new(FlyoutResizeApp, Vec2::new(800.0, 600.0));
    let spec = ResizableSpec::new(UiStateScope::Session("flyout-zero-jump".to_owned()))
        .with_edges(ResizeEdges::AutoFromPlacement)
        .with_min_size(Vec2::new(220.0, 220.0))
        .with_max_size_policy(PopupMaxSizePolicy::SafeArea);

    {
        let st = runtime.state_mut();
        st.floating_rect = Some(Rect::new(40.0, 40.0, 260.0, 260.0));
        st.sizing = FlyoutSizing::fixed_width_auto_height(260.0, 80.0);
        st.body_mode = FlyoutBodyMode::SingleBox(260.0);
        st.resizable = spec.clone();
        st.avoidance = Some(FlyoutAvoidanceConfig {
            shrink_axes: AvoidanceShrinkAxes::Both,
            ..FlyoutAvoidanceConfig::default()
        });
        st.exclusion_zone =
            Some(ExclusionZone::new(Rect::new(0.0, 200.0, 800.0, 400.0)).with_gap(8.0));
    }
    runtime.invalidate();
    for _ in 0..20 {
        let _ = runtime.frame(0.05);
    }
    let compressed = flyout_bounds(&runtime);
    assert!(
        compressed.height() < 200.0,
        "avoidance should compress default height below spec.min_size (220): {compressed:?}"
    );

    let bottom_edge = Vec2::new(compressed.origin.x + 120.0, compressed.max().y - 2.0);
    runtime.pointer_move(bottom_edge);
    runtime.pointer_down(bottom_edge, PointerButton::Left);
    let _ = runtime.frame(0.016);
    let on_press = flyout_bounds(&runtime);
    assert!(
        (on_press.height() - compressed.height()).abs() < 1.0,
        "begin_drag must have zero jump: before={compressed:?}, on_press={on_press:?}"
    );
    runtime.pointer_up(bottom_edge, PointerButton::Left);
    let _ = runtime.frame(1.0);

    let spec2 = ResizableSpec::new(UiStateScope::Session("flyout-return-default".to_owned()))
        .with_edges(ResizeEdges::AutoFromPlacement)
        .with_min_size(Vec2::new(220.0, 220.0))
        .with_max_size_policy(PopupMaxSizePolicy::SafeArea);
    {
        let st = runtime.state_mut();
        st.floating_rect = Some(Rect::new(40.0, 40.0, 260.0, 150.0));
        st.sizing = FlyoutSizing::fixed(260.0, 150.0);
        st.body_mode = FlyoutBodyMode::SingleBox(80.0);
        st.resizable = spec2;
        st.avoidance = None;
        st.exclusion_zone =
            Some(ExclusionZone::new(Rect::new(0.0, 420.0, 800.0, 180.0)).with_gap(8.0));
    }
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    let default_rect = flyout_bounds(&runtime);
    assert!(
        (default_rect.height() - 150.0).abs() < 1.5,
        "default_rect={default_rect:?}"
    );

    let b0 = Vec2::new(default_rect.origin.x + 120.0, default_rect.max().y - 2.0);
    drag_between(&mut runtime, b0, Vec2::new(b0.x, b0.y + 120.0));
    let enlarged = flyout_bounds(&runtime);
    assert!(
        (enlarged.height() - 270.0).abs() < 1.5,
        "enlarged={enlarged:?}"
    );

    let b1 = Vec2::new(enlarged.origin.x + 120.0, enlarged.max().y - 2.0);
    drag_between(&mut runtime, b1, Vec2::new(b1.x, b1.y - 120.0));
    let returned = flyout_bounds(&runtime);
    assert!(
        (returned.height() - 150.0).abs() < 1.5,
        "must smoothly drag back to original default height 150, got {returned:?}"
    );
}

#[test]
fn content_fit_policy_caps_short_flyout_at_content_plus_breathing_room() {
    let mut runtime = AppRuntime::new(FlyoutResizeApp, Vec2::new(1000.0, 800.0));
    let spec = ResizableSpec::new(UiStateScope::Session("flyout-short-content-fit".to_owned()))
        .with_edges(ResizeEdges::AutoFromPlacement)
        .with_min_size(Vec2::new(160.0, 100.0));
    {
        let st = runtime.state_mut();
        st.floating_rect = Some(Rect::new(80.0, 80.0, 240.0, 120.0));
        st.sizing = FlyoutSizing::fixed_width_auto_height(240.0, 80.0);
        st.body_mode = FlyoutBodyMode::SingleBox(80.0);
        st.resizable = spec;
    }
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let default_rect = flyout_bounds(&runtime);
    let expected_max = default_rect.size + DEFAULT_RESIZABLE_BREATHING_ROOM;

    let br = Vec2::new(default_rect.max().x - 4.0, default_rect.max().y - 4.0);
    drag_between(&mut runtime, br, Vec2::new(br.x + 400.0, br.y + 400.0));
    let capped = flyout_bounds(&runtime);
    assert!(
        (capped.width() - expected_max.x).abs() < 1.5,
        "short flyout max width should be content_fit.x + breathing_room.x ({}), got {capped:?}",
        expected_max.x
    );
    assert!(
        (capped.height() - expected_max.y).abs() < 1.5,
        "short flyout max height should be content_fit.y + breathing_room.y ({}), got {capped:?}",
        expected_max.y
    );
}

#[test]
fn long_list_content_fit_caps_at_effective_safe_with_zero_deadzone_on_pullback() {
    let persist_key = PersistKey::new("popup/test/long-list-safe-cap");
    let mut runtime = AppRuntime::new(FlyoutResizeApp, Vec2::new(800.0, 600.0));
    let spec = ResizableSpec::new(UiStateScope::Persistent(persist_key))
        .with_edges(ResizeEdges::AutoFromPlacement)
        .with_min_size(Vec2::new(180.0, 120.0));
    {
        let st = runtime.state_mut();
        st.floating_rect = Some(Rect::new(40.0, 8.0, 260.0, 220.0));
        st.sizing = FlyoutSizing::fixed(260.0, 220.0);
        st.body_mode = FlyoutBodyMode::SingleBox(900.0);
        st.exclusion_zone =
            Some(ExclusionZone::new(Rect::new(0.0, 360.0, 800.0, 240.0)).with_gap(8.0));
        st.resizable = spec.clone();
    }
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let initial = flyout_bounds(&runtime);
    assert!(
        (initial.height() - 220.0).abs() < 1.5,
        "initial={initial:?}"
    );
    let expected_safe_h = 344.0;

    let bottom0 = Vec2::new(initial.origin.x + 120.0, initial.max().y - 2.0);
    drag_between(
        &mut runtime,
        bottom0,
        Vec2::new(bottom0.x, bottom0.y + 300.0),
    );
    let maxed = flyout_bounds(&runtime);
    assert!(
        (maxed.height() - expected_safe_h).abs() < 1.5,
        "long list max height must equal effective_safe.y ({expected_safe_h}), got {maxed:?}"
    );
    let saved = runtime
        .resolve_popup_desired_size(FLYOUT_KEY, &spec)
        .expect("desired size should be saved");
    assert!(
        saved
            .height
            .is_some_and(|h| (h - expected_safe_h).abs() < 1.5),
        "committed height must be clamped to effective_safe.y without overshoot: {saved:?}"
    );

    let bottom1 = Vec2::new(maxed.origin.x + 120.0, maxed.max().y - 2.0);
    drag_between(
        &mut runtime,
        bottom1,
        Vec2::new(bottom1.x, bottom1.y - 40.0),
    );
    let pulled_back = flyout_bounds(&runtime);
    assert!(
        (pulled_back.height() - (expected_safe_h - 40.0)).abs() < 1.5,
        "pullback from safe cap must respond immediately with zero deadzone: {pulled_back:?}"
    );
}

#[test]
fn single_axis_width_drag_keeps_height_adaptive_for_wrapped_text_and_activates_scroll() {
    let mut runtime = AppRuntime::new(FlyoutResizeApp, Vec2::new(800.0, 400.0));
    let spec = ResizableSpec::new(UiStateScope::Session("flyout-single-axis-wrap".to_owned()))
        .with_edges(ResizeEdges::AutoFromPlacement)
        .with_min_size(Vec2::new(120.0, 80.0))
        .with_max_size_policy(PopupMaxSizePolicy::SafeArea);
    let paragraph = "Adaptive wrapped text content inside a resizable flyout should shrink vertically when widened and grow up to the exclusion-aware safe area with scrollbars when narrowed. "
        .repeat(2);
    {
        let st = runtime.state_mut();
        st.floating_rect = Some(Rect::new(40.0, 8.0, 260.0, 160.0));
        st.sizing = FlyoutSizing::fixed_width_auto_height(260.0, 80.0);
        st.body_mode = FlyoutBodyMode::WrappedParagraph(paragraph.clone());
        st.exclusion_zone =
            Some(ExclusionZone::new(Rect::new(0.0, 320.0, 800.0, 80.0)).with_gap(8.0));
        st.resizable = spec.clone();
    }
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    let initial = flyout_bounds(&runtime);

    let right0 = Vec2::new(
        initial.max().x - 2.0,
        initial.origin.y + initial.height() * 0.5,
    );
    drag_between(&mut runtime, right0, Vec2::new(right0.x + 220.0, right0.y));
    let widened = flyout_bounds(&runtime);
    let desired_after_widen = runtime
        .resolve_popup_desired_size(FLYOUT_KEY, &spec)
        .expect("width should be locked");
    assert!(desired_after_widen.width.is_some());
    assert_eq!(
        desired_after_widen.height, None,
        "horizontal edge drag must leave height adaptive (None)"
    );
    assert!(
        widened.height() + 10.0 < initial.height(),
        "widening wrapped text should automatically shrink height: initial={initial:?}, widened={widened:?}"
    );

    runtime.state_mut().body_mode = FlyoutBodyMode::WrappedParagraph(paragraph.repeat(4));
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    let before_narrow = flyout_bounds(&runtime);
    let right1 = Vec2::new(
        before_narrow.max().x - 2.0,
        before_narrow.origin.y + before_narrow.height() * 0.5,
    );
    drag_between(&mut runtime, right1, Vec2::new(right1.x - 320.0, right1.y));
    let narrowed = flyout_bounds(&runtime);
    let desired_after_narrow = runtime
        .resolve_popup_desired_size(FLYOUT_KEY, &spec)
        .expect("width should remain locked");
    assert_eq!(
        desired_after_narrow.height, None,
        "narrowing horizontal edge must keep height adaptive (None)"
    );
    assert!(
        (narrowed.height() - 304.0).abs() < 1.5,
        "narrowed long wrapped text must grow to effective_safe.y (304), got {narrowed:?}"
    );
    let body_scroll = runtime
        .scroll_areas()
        .iter()
        .find(|area| area.scrollbar_host_rect.is_some())
        .expect("flyout body scroll area should be registered");
    assert!(
        body_scroll.content_size.y > body_scroll.viewport.height() + 1.0,
        "overflowing wrapped text at safe area cap must activate vertical scrolling: viewport={:?}, content={:?}",
        body_scroll.viewport,
        body_scroll.content_size
    );
}

#[test]
fn content_shrink_clamps_effective_size_without_polluting_desired_size() {
    let persist_key = PersistKey::new("popup/test/content-shrink-clamp");
    let mut runtime = AppRuntime::new(FlyoutResizeApp, Vec2::new(1000.0, 800.0));
    let spec = ResizableSpec::new(UiStateScope::Persistent(persist_key))
        .with_edges(ResizeEdges::AutoFromPlacement)
        .with_min_size(Vec2::new(160.0, 100.0));
    {
        let st = runtime.state_mut();
        st.floating_rect = Some(Rect::new(80.0, 80.0, 260.0, 260.0));
        st.sizing = FlyoutSizing::fixed_width_auto_height(260.0, 80.0);
        st.body_mode = FlyoutBodyMode::SingleBox(260.0);
        st.resizable = spec.clone();
    }
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    let initial = flyout_bounds(&runtime);

    let bottom = Vec2::new(initial.origin.x + 120.0, initial.max().y - 2.0);
    drag_between(&mut runtime, bottom, Vec2::new(bottom.x, bottom.y + 36.0));
    let committed = flyout_bounds(&runtime);
    let saved_h = committed.height();
    assert!(
        (saved_h - (initial.height() + 36.0)).abs() < 1.5,
        "committed={committed:?}, initial={initial:?}"
    );

    runtime.state_mut().body_mode = FlyoutBodyMode::SingleBox(100.0);
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    let clamped = flyout_bounds(&runtime);
    assert!(
        clamped.height() + 40.0 < saved_h,
        "effective height should clamp when content shrinks: clamped={clamped:?}, saved_h={saved_h}"
    );
    let desired_during_short = runtime
        .resolve_popup_desired_size(FLYOUT_KEY, &spec)
        .expect("desired size must stay persisted");
    assert!(
        desired_during_short
            .height
            .is_some_and(|h| (h - saved_h).abs() < 1.5),
        "desired_size must not be polluted by temporary content shrink: {desired_during_short:?}"
    );

    runtime.state_mut().body_mode = FlyoutBodyMode::SingleBox(260.0);
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    let restored = flyout_bounds(&runtime);
    assert!(
        (restored.height() - saved_h).abs() < 1.5,
        "height must restore after content grows back: restored={restored:?}, saved_h={saved_h}"
    );
}

#[test]
fn virtual_fixed_row_content_fit_includes_header_footer_and_padding_chrome() {
    let mut runtime = AppRuntime::new(FlyoutResizeApp, Vec2::new(1000.0, 800.0));
    let spec = ResizableSpec::new(UiStateScope::Session(
        "flyout-virtual-fixed-row-chrome".to_owned(),
    ))
    .with_edges(ResizeEdges::AutoFromPlacement)
    .with_min_size(Vec2::new(180.0, 120.0));
    let row_height = 30.0;
    let total_rows = 10;
    let virtual_rows_h = row_height * total_rows as f32;
    {
        let st = runtime.state_mut();
        st.floating_rect = Some(Rect::new(80.0, 40.0, 260.0, 220.0));
        st.sizing = FlyoutSizing::fixed(260.0, 220.0);
        st.body_mode = FlyoutBodyMode::VirtualFixedRow {
            row_height,
            total_rows,
            header_height: 40.0,
            footer_height: 40.0,
        };
        st.resizable = spec.clone();
    }
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    let initial = flyout_bounds(&runtime);
    assert!(
        (initial.height() - 220.0).abs() < 1.5,
        "initial capped height should be ~220dp, got {initial:?}"
    );

    let bottom0 = Vec2::new(initial.origin.x + 120.0, initial.max().y - 2.0);
    drag_between(
        &mut runtime,
        bottom0,
        Vec2::new(bottom0.x, bottom0.y + 500.0),
    );
    let maxed = flyout_bounds(&runtime);
    let pure_rows_cap = virtual_rows_h + DEFAULT_RESIZABLE_BREATHING_ROOM.y;
    assert!(
        maxed.height() > pure_rows_cap + 100.0,
        "VirtualFixedRow content_fit.y must include header/footer/padding chrome (> {}): got {maxed:?}",
        pure_rows_cap + 100.0
    );
    assert!(
        maxed.height() < 700.0,
        "medium VirtualFixedRow should be capped by content_fit + breathing_room instead of safe_area: {maxed:?}"
    );

    let bottom1 = Vec2::new(maxed.origin.x + 120.0, maxed.max().y - 2.0);
    drag_between(
        &mut runtime,
        bottom1,
        Vec2::new(bottom1.x, bottom1.y - 30.0),
    );
    let pulled_back = flyout_bounds(&runtime);
    assert!(
        (pulled_back.height() - (maxed.height() - 30.0)).abs() < 1.5,
        "pullback from VirtualFixedRow cap must respond with zero deadzone: maxed={maxed:?}, pulled_back={pulled_back:?}"
    );
}
