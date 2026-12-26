use std::time::Duration;

use unbound_app::prelude::*;
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EdgeAutoScrollLease,
    EventOutcome, Modifiers, ViewBuilder,
};
use unbound_gpu::data::{
    BlendMode, GpuClipNode, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement, pack_rgba8,
};
use unbound_input::{HitRegion, PointerButton};
use unbound_math::{Color, Rect, Vec2};
use unbound_platform::backend::should_emit_capture_lost;
use unbound_platform::window::PlatformEvent;
use unbound_theme::{ThemeKind, Token};
use unbound_widgets::generic_data_table::{
    DataColumnSpec, DataTableEvent, GenericDataTableDesc, GenericDataTableState,
};
use unbound_widgets::{ScrollableArea, WidgetOutput};
use unbound_workspace::drag::{ActiveDragKind, DragSessionArbitrator};
use unbound_workspace::{SlotId, WindowId};

#[test]
fn l1_platform_capture_lost_predicate_and_event_contract() {
    assert!(
        should_emit_capture_lost(false, false),
        "external capture preemption must emit CaptureLost"
    );
    assert!(
        !should_emit_capture_lost(true, false),
        "self-initiated release must not emit CaptureLost"
    );
    assert!(
        !should_emit_capture_lost(false, true),
        "capture staying on self window must not emit CaptureLost"
    );
    assert!(
        !should_emit_capture_lost(true, true),
        "self-initiated release targeting self must not emit CaptureLost"
    );

    let ev = PlatformEvent::CaptureLost;
    assert!(matches!(ev, PlatformEvent::CaptureLost));
}

#[test]
fn l1_marquee_mode_strict_priority_alt_gt_ctrl_gt_shift_gt_replace() {
    let cases = [
        (false, false, false, MarqueeMode::Replace),
        (false, false, true, MarqueeMode::Add),
        (false, true, false, MarqueeMode::Toggle),
        (false, true, true, MarqueeMode::Toggle),
        (true, false, false, MarqueeMode::Subtract),
        (true, false, true, MarqueeMode::Subtract),
        (true, true, false, MarqueeMode::Subtract),
        (true, true, true, MarqueeMode::Subtract),
    ];
    for (alt, ctrl, shift, expected) in cases {
        assert_eq!(
            MarqueeMode::from_modifiers(alt, ctrl, shift),
            expected,
            "priority mismatch for (alt={alt}, ctrl={ctrl}, shift={shift})"
        );
    }
}

#[test]
fn l1_marquee_threshold_deadzone_and_true_press_anchor() {
    assert!((DEFAULT_MARQUEE_THRESHOLD_DP - 5.0).abs() < 1e-6);

    let mut session = MarqueeSession::new();
    assert!(session.is_idle());
    assert_eq!(session.phase(), MarqueePhase::Idle);
    assert_eq!(session.content_rect(), None);

    let press_vp = Vec2::new(100.0, 120.0);
    let press_content = Vec2::new(240.0, 520.0);
    session.begin_pending(press_vp, press_content, MarqueeMode::Replace);
    assert!(session.is_pending());
    assert!(!session.is_active());
    assert_eq!(session.content_rect(), None);

    let sub_moves = [
        Vec2::new(100.0, 120.0),
        Vec2::new(104.99, 120.0),
        Vec2::new(103.0, 123.9),
    ];
    for vp in sub_moves {
        let delta = vp - press_vp;
        assert!(delta.length() < DEFAULT_MARQUEE_THRESHOLD_DP);
        let changed = session.update_pointer(vp, press_content + delta, MarqueeMode::Replace);
        assert!(
            !changed,
            "sub-threshold move {vp:?} (dist={}) must not promote marquee",
            delta.length()
        );
        assert!(session.is_pending());
        assert_eq!(session.content_rect(), None);
    }

    let cross_vp = Vec2::new(103.0, 124.0);
    let cross_content = press_content + Vec2::new(3.0, 4.0);
    assert!(session.update_pointer(cross_vp, cross_content, MarqueeMode::Add));
    assert!(session.is_active());
    assert_eq!(
        session.phase(),
        MarqueePhase::Active {
            anchor_content: press_content,
            current_content: cross_content,
            mode: MarqueeMode::Add,
        }
    );
    assert_eq!(
        session.content_rect(),
        Some(Rect::new(press_content.x, press_content.y, 3.0, 4.0))
    );

    let rev_vp = Vec2::new(70.0, 80.0);
    let rev_content = Vec2::new(210.0, 480.0);
    assert!(session.update_pointer(rev_vp, rev_content, MarqueeMode::Toggle));
    assert_eq!(
        session.content_rect(),
        Some(Rect::new(210.0, 480.0, 30.0, 40.0))
    );
    assert_eq!(session.mode(), Some(MarqueeMode::Toggle));
}

#[test]
fn l1_marquee_2d_content_projection_and_dual_axis_scroll_clip() {
    let viewport = Rect::new(20.0, 60.0, 300.0, 200.0);
    let mut session = MarqueeSession::new();

    let scroll_start = Vec2::new(100.0, 150.0);
    let p0_vp = Vec2::new(120.0, 140.0);
    let p0_content = Vec2::new(
        p0_vp.x - viewport.origin.x + scroll_start.x,
        p0_vp.y - viewport.origin.y + scroll_start.y,
    );
    assert_eq!(p0_content, Vec2::new(200.0, 230.0));

    session.begin_pending(p0_vp, p0_content, MarqueeMode::Replace);

    let scroll_after = Vec2::new(280.0, 360.0);
    let p1_vp = Vec2::new(310.0, 250.0);
    let p1_content = Vec2::new(
        p1_vp.x - viewport.origin.x + scroll_after.x,
        p1_vp.y - viewport.origin.y + scroll_after.y,
    );
    assert_eq!(p1_content, Vec2::new(570.0, 550.0));
    assert!(session.update_pointer(p1_vp, p1_content, MarqueeMode::Replace));

    assert_eq!(
        session.content_rect(),
        Some(Rect::new(200.0, 230.0, 370.0, 320.0))
    );

    let projected = session
        .viewport_rect(viewport, scroll_after)
        .expect("marquee should be partially visible");
    assert_eq!(projected, Rect::new(20.0, 60.0, 290.0, 190.0));

    let projected_br = session
        .viewport_rect(viewport, Vec2::new(100.0, 150.0))
        .expect("marquee should intersect bottom-right of viewport");
    assert_eq!(projected_br, Rect::new(120.0, 140.0, 200.0, 120.0));
}

#[test]
fn l1_marquee_viewport_rect_returns_none_when_fully_outside_all_four_edges() {
    let viewport = Rect::new(20.0, 60.0, 300.0, 200.0);
    let mut session = MarqueeSession::new();
    session.begin_pending(
        Vec2::new(100.0, 100.0),
        Vec2::new(200.0, 230.0),
        MarqueeMode::Replace,
    );
    assert!(session.update_pointer(
        Vec2::new(200.0, 180.0),
        Vec2::new(570.0, 550.0),
        MarqueeMode::Replace,
    ));

    assert_eq!(
        session.viewport_rect(viewport, Vec2::new(100.0, 150.0)),
        Some(Rect::new(120.0, 140.0, 200.0, 120.0))
    );

    assert_eq!(
        session.viewport_rect(viewport, Vec2::new(-200.0, 200.0)),
        None
    );
    assert_eq!(
        session.viewport_rect(viewport, Vec2::new(600.0, 200.0)),
        None
    );
    assert_eq!(session.viewport_rect(viewport, Vec2::new(200.0, 0.0)), None);
    assert_eq!(
        session.viewport_rect(viewport, Vec2::new(200.0, 600.0)),
        None
    );
}

#[test]
fn l1_strict_positive_area_intersection_and_hit_items() {
    let base = Rect::new(100.0, 100.0, 80.0, 60.0);

    assert!(!rects_strictly_intersect(
        base,
        Rect::new(180.0, 100.0, 40.0, 60.0)
    ));
    assert!(!rects_strictly_intersect(
        base,
        Rect::new(60.0, 100.0, 40.0, 60.0)
    ));
    assert!(!rects_strictly_intersect(
        base,
        Rect::new(100.0, 160.0, 80.0, 40.0)
    ));
    assert!(!rects_strictly_intersect(
        base,
        Rect::new(100.0, 60.0, 80.0, 40.0)
    ));
    assert!(!rects_strictly_intersect(
        base,
        Rect::new(180.0, 160.0, 40.0, 40.0)
    ));

    assert!(!rects_strictly_intersect(
        base,
        Rect::new(120.0, 120.0, 0.0, 20.0)
    ));
    assert!(!rects_strictly_intersect(
        base,
        Rect::new(120.0, 120.0, 20.0, 0.0)
    ));
    assert!(!rects_strictly_intersect(
        Rect::new(120.0, 120.0, 0.0, 20.0),
        base
    ));
    assert!(!rects_strictly_intersect(
        base,
        Rect::new(120.0, 120.0, -10.0, 20.0)
    ));

    assert!(rects_strictly_intersect(
        base,
        Rect::new(179.5, 159.5, 20.0, 20.0)
    ));
    assert!(rects_strictly_intersect(
        base,
        Rect::new(110.0, 110.0, 20.0, 20.0)
    ));

    let items = [
        Rect::new(180.0, 100.0, 50.0, 50.0),
        Rect::new(120.0, 120.0, 0.0, 20.0),
        Rect::new(150.0, 140.0, 50.0, 50.0),
        Rect::new(10.0, 10.0, 30.0, 30.0),
        Rect::new(90.0, 90.0, 20.0, 20.0),
    ];
    assert_eq!(hit_items_strict(base, &items), vec![2, 4]);
    assert!(hit_items_strict(Rect::new(100.0, 100.0, 0.0, 50.0), &items).is_empty());
}

#[test]
fn l1_edge_autoscroll_2d_axis_mask_quadratic_ease_and_outer_cap() {
    let viewport = Rect::new(0.0, 60.0, 400.0, 300.0);
    let cfg = EdgeAutoScrollConfig::default();
    assert!((cfg.edge_margin_dp - 36.0).abs() < 1e-6);
    assert!((cfg.min_speed_dp_s - 120.0).abs() < 1e-6);
    assert!((cfg.inner_max_speed_dp_s - 1600.0).abs() < 1e-6);
    assert!((cfg.outer_max_speed_dp_s - 3200.0).abs() < 1e-6);

    for x in [-80.0_f32, 0.0, 5.0, 395.0, 480.0] {
        let vel = compute_edge_autoscroll_velocity_2d(
            viewport,
            Vec2::new(x, 210.0),
            EdgeScrollAxes::VERTICAL,
            &cfg,
        );
        assert_eq!(vel.x, 0.0, "vertical-only mask must zero out x at x={x}");
        assert_eq!(vel.y, 0.0, "center y must not autoscroll");
        let delta = compute_edge_autoscroll_2d(
            viewport,
            Vec2::new(x, 355.0),
            EdgeScrollAxes::VERTICAL,
            &cfg,
            0.016,
        );
        assert_eq!(delta.x, 0.0);
        assert!(delta.y > 0.0);
    }

    let inner_ys = [324.01_f32, 333.0, 342.0, 351.0, 360.0];
    let mut prev_vy = 0.0_f32;
    for y in inner_ys {
        let vy = compute_edge_autoscroll_velocity_2d(
            viewport,
            Vec2::new(200.0, y),
            EdgeScrollAxes::VERTICAL,
            &cfg,
        )
        .y;
        assert!(
            (120.0..=1600.0).contains(&vy),
            "inner hotzone speed out of [120, 1600] at y={y}: {vy}"
        );
        assert!(
            vy > prev_vy,
            "inner hotzone must be strictly monotonic at y={y}: {vy} <= {prev_vy}"
        );
        prev_vy = vy;
    }
    let mid_vy = compute_edge_autoscroll_velocity_2d(
        viewport,
        Vec2::new(200.0, 342.0),
        EdgeScrollAxes::VERTICAL,
        &cfg,
    )
    .y;
    assert!(
        (mid_vy - 490.0).abs() < 1e-3,
        "expected quadratic midpoint 490.0, got {mid_vy}"
    );
    let edge_vy = compute_edge_autoscroll_velocity_2d(
        viewport,
        Vec2::new(200.0, 360.0),
        EdgeScrollAxes::VERTICAL,
        &cfg,
    )
    .y;
    assert!((edge_vy - 1600.0).abs() < 1e-3);

    let out_half = compute_edge_autoscroll_velocity_2d(
        viewport,
        Vec2::new(200.0, 378.0),
        EdgeScrollAxes::VERTICAL,
        &cfg,
    )
    .y;
    assert!(
        (out_half - 2400.0).abs() < 1e-3,
        "expected 2400.0 at half margin overshoot, got {out_half}"
    );

    let out_full = compute_edge_autoscroll_velocity_2d(
        viewport,
        Vec2::new(200.0, 396.0),
        EdgeScrollAxes::VERTICAL,
        &cfg,
    )
    .y;
    assert!((out_full - 3200.0).abs() < 1e-3);

    let out_far = compute_edge_autoscroll_velocity_2d(
        viewport,
        Vec2::new(200.0, 900.0),
        EdgeScrollAxes::VERTICAL,
        &cfg,
    )
    .y;
    assert!(
        (out_far - 3200.0).abs() < 1e-3,
        "overshoot must cap at 3200 dp/s, got {out_far}"
    );

    let top_far = compute_edge_autoscroll_velocity_2d(
        viewport,
        Vec2::new(200.0, -100.0),
        EdgeScrollAxes::VERTICAL,
        &cfg,
    )
    .y;
    assert!((top_far + 3200.0).abs() < 1e-3);

    assert_eq!(
        compute_edge_autoscroll_2d(
            viewport,
            Vec2::new(395.0, 355.0),
            EdgeScrollAxes::BOTH,
            &cfg,
            0.0
        ),
        Vec2::ZERO
    );
    assert_eq!(
        compute_edge_autoscroll_2d(
            viewport,
            Vec2::new(395.0, 355.0),
            EdgeScrollAxes::NONE,
            &cfg,
            0.016
        ),
        Vec2::ZERO
    );
}

const TOOLBAR_NODE: u64 = 10;
const SCROLL_AREA_ID: u64 = 100;
const BG_NODE_ID: u64 = 200;
const ITEMS_NODE_ID: u64 = 300;
const OVERLAY_NODE_ID: u64 = 400;

const WINDOW_W: f32 = 600.0;
const WINDOW_H: f32 = 360.0;
const TOOLBAR_RECT: Rect = Rect {
    origin: Vec2 { x: 0.0, y: 0.0 },
    size: Vec2 { x: 600.0, y: 60.0 },
};
const VIEWPORT_RECT: Rect = Rect {
    origin: Vec2 { x: 0.0, y: 60.0 },
    size: Vec2 { x: 600.0, y: 300.0 },
};
const CONTENT_HEIGHT: f32 = 1200.0;
const ITEM_COUNT: usize = 18;

fn item_content_rects() -> Vec<Rect> {
    (0..ITEM_COUNT)
        .map(|i| Rect::new(24.0, 20.0 + i as f32 * 60.0, 240.0, 40.0))
        .collect()
}

fn solid_rect_primitive(rect: Rect, rgba: [u8; 4], z: u16, clip_idx: u32) -> GpuPrimitiveInstance {
    let flags = PrimFlags::with_sub(SubElement::Background, PrimFlags::DIRECT_RGBA_FILL);
    let mut p = unbound_widgets::primitive::instance(
        rect,
        [0.0; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    p.fill_token_or_uv = pack_rgba8(rgba);
    p.clip_idx = clip_idx;
    p.prim_type_and_flags =
        GpuPrimitiveInstance::pack_type(PrimType::RoundedRect, BlendMode::Normal, flags.bits());
    p
}

#[derive(Default)]
struct MarqueeScrollTestApp;

struct MarqueeScrollState {
    marquee: MarqueeSession,
    selected: Vec<usize>,
    baseline_selection: Vec<usize>,
    last_pointer_viewport: Vec2,
    scroll_offset: Vec2,
    commit_count: u32,
    cancel_count: u32,
    observed_modifiers: Vec<Modifiers>,
    items: Vec<Rect>,
}

impl MarqueeScrollState {
    fn to_content(&self, viewport_pos: Vec2, scroll_offset: Vec2) -> Vec2 {
        Vec2::new(
            viewport_pos.x - VIEWPORT_RECT.origin.x + scroll_offset.x,
            viewport_pos.y - VIEWPORT_RECT.origin.y + scroll_offset.y,
        )
    }

    fn recompute_selection(&mut self) {
        let Some(mrect) = self.marquee.content_rect() else {
            return;
        };
        let mode = self.marquee.mode().unwrap_or(MarqueeMode::Replace);
        let hits = hit_items_strict(mrect, &self.items);
        self.selected = match mode {
            MarqueeMode::Replace => hits,
            MarqueeMode::Add => {
                let mut merged = self.baseline_selection.clone();
                for idx in hits {
                    if !merged.contains(&idx) {
                        merged.push(idx);
                    }
                }
                merged.sort_unstable();
                merged
            }
            MarqueeMode::Toggle => {
                let mut toggled = self.baseline_selection.clone();
                for idx in hits {
                    if let Some(pos) = toggled.iter().position(|&v| v == idx) {
                        toggled.remove(pos);
                    } else {
                        toggled.push(idx);
                    }
                }
                toggled.sort_unstable();
                toggled
            }
            MarqueeMode::Subtract => self
                .baseline_selection
                .iter()
                .copied()
                .filter(|idx| !hits.contains(idx))
                .collect(),
        };
    }

    fn cancel_active_session(&mut self, ctx: &mut AppContext) -> DirtyFlags {
        if self.marquee.is_idle() {
            return DirtyFlags::NONE;
        }
        self.marquee.cancel();
        self.selected = self.baseline_selection.clone();
        self.cancel_count += 1;
        ctx.clear_edge_autoscroll();
        let _ = ctx.cancel_marquee_select();
        ctx.release_capture();
        DirtyFlags::PAINT
    }
}

impl Application for MarqueeScrollTestApp {
    type State = MarqueeScrollState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        MarqueeScrollState {
            marquee: MarqueeSession::new(),
            selected: Vec::new(),
            baseline_selection: Vec::new(),
            last_pointer_viewport: Vec2::ZERO,
            scroll_offset: Vec2::ZERO,
            commit_count: 0,
            cancel_count: 0,
            observed_modifiers: Vec::new(),
            items: item_content_rects(),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        let mode_now = |c: &AppContext| {
            let m = c.modifiers();
            MarqueeMode::from_modifiers(m.alt, m.ctrl, m.shift)
        };

        let dirty = match event {
            AppEvent::PointerDown {
                pos,
                target,
                button,
                ..
            } => {
                if button == PointerButton::Left && target == Some(BG_NODE_ID) {
                    let scroll = ctx.scroll_offset(SCROLL_AREA_ID);
                    state.scroll_offset = scroll;
                    state.baseline_selection = state.selected.clone();
                    state.last_pointer_viewport = pos;
                    let content_pt = state.to_content(pos, scroll);
                    state.marquee.begin_pending(pos, content_pt, mode_now(ctx));
                    ctx.request_capture(BG_NODE_ID);
                    DirtyFlags::PAINT
                } else if button == PointerButton::Right && !state.marquee.is_idle() {
                    state.cancel_active_session(ctx)
                } else {
                    DirtyFlags::NONE
                }
            }
            AppEvent::PointerMove { pos, .. } | AppEvent::Drag { pos, .. } => {
                if state.marquee.is_idle() {
                    DirtyFlags::NONE
                } else {
                    let was_active = state.marquee.is_active();
                    let scroll = ctx.scroll_offset(SCROLL_AREA_ID);
                    state.scroll_offset = scroll;
                    state.last_pointer_viewport = pos;
                    let content_pt = state.to_content(pos, scroll);
                    let changed = state.marquee.update_pointer(pos, content_pt, mode_now(ctx));
                    if state.marquee.is_active() {
                        if !was_active {
                            let _ = ctx.begin_marquee_select(SCROLL_AREA_ID);
                        }
                        ctx.set_edge_autoscroll(Some(
                            EdgeAutoScrollLease::new(
                                SCROLL_AREA_ID,
                                VIEWPORT_RECT,
                                pos,
                                EdgeScrollAxes::VERTICAL,
                            )
                            .with_config(EdgeAutoScrollConfig::default()),
                        ));
                        state.recompute_selection();
                    }
                    if changed || state.marquee.is_active() {
                        DirtyFlags::PAINT
                    } else {
                        DirtyFlags::NONE
                    }
                }
            }
            AppEvent::ScrollChanged { target, offset } if target == SCROLL_AREA_ID => {
                state.scroll_offset = offset;
                if state.marquee.is_active() {
                    let content_pt = state.to_content(state.last_pointer_viewport, offset);
                    if state.marquee.update_content_point(content_pt) {
                        state.recompute_selection();
                    }
                    DirtyFlags::PAINT
                } else {
                    DirtyFlags::NONE
                }
            }
            AppEvent::Key {
                key,
                pressed,
                modifiers,
            } => {
                state.observed_modifiers.push(ctx.modifiers());
                let _ = modifiers;
                if pressed && key == AppKey::Escape && !state.marquee.is_idle() {
                    state.cancel_active_session(ctx)
                } else if !state.marquee.is_idle() {
                    if state.marquee.update_modifiers(mode_now(ctx)) && state.marquee.is_active() {
                        state.recompute_selection();
                        DirtyFlags::PAINT
                    } else {
                        DirtyFlags::NONE
                    }
                } else {
                    DirtyFlags::NONE
                }
            }
            AppEvent::PointerUp { button, .. } | AppEvent::DragEnd { button, .. } => {
                if button == PointerButton::Left && !state.marquee.is_idle() {
                    let committed = state.marquee.commit();
                    ctx.clear_edge_autoscroll();
                    let _ = ctx.finish_marquee_select(SCROLL_AREA_ID);
                    ctx.release_capture();
                    if committed.is_some() {
                        state.commit_count += 1;
                    }
                    DirtyFlags::PAINT
                } else {
                    DirtyFlags::NONE
                }
            }
            AppEvent::PointerCancel { .. } | AppEvent::WindowFocused(false) => {
                state.cancel_active_session(ctx)
            }
            AppEvent::Tick { .. } => {
                if !state.marquee.is_idle()
                    && state.marquee.update_modifiers(mode_now(ctx))
                    && state.marquee.is_active()
                {
                    state.recompute_selection();
                    DirtyFlags::PAINT
                } else {
                    DirtyFlags::NONE
                }
            }
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let mut tb = WidgetOutput::default();
        tb.primitives.push(solid_rect_primitive(
            TOOLBAR_RECT,
            [36, 40, 48, 255],
            10,
            unbound_gpu::CLIP_NONE,
        ));
        ui.push(TOOLBAR_NODE, tb);

        let mut bg = WidgetOutput::default();
        bg.primitives.push(solid_rect_primitive(
            VIEWPORT_RECT,
            [24, 26, 32, 255],
            5,
            unbound_gpu::CLIP_NONE,
        ));
        bg.hit = Some(HitRegion::ui(BG_NODE_ID, 5, VIEWPORT_RECT));
        ui.push(BG_NODE_ID, bg);
        ui.register_scroll_area(ScrollableArea::vertical(
            SCROLL_AREA_ID,
            VIEWPORT_RECT,
            CONTENT_HEIGHT,
            unbound_widgets::ScrollPersistence::Ephemeral,
        ));

        let scroll = ui.scroll_offset(SCROLL_AREA_ID);
        let mut items_out = WidgetOutput::default();
        let clip_idx =
            items_out.push_clip(GpuClipNode::from_aabb(VIEWPORT_RECT.to_min_max_array()));
        for (idx, content_rect) in state.items.iter().enumerate() {
            let vp_rect = Rect::new(
                VIEWPORT_RECT.origin.x + content_rect.origin.x - scroll.x,
                VIEWPORT_RECT.origin.y + content_rect.origin.y - scroll.y,
                content_rect.size.x,
                content_rect.size.y,
            );
            if vp_rect.max().y <= VIEWPORT_RECT.origin.y
                || vp_rect.origin.y >= VIEWPORT_RECT.max().y
            {
                continue;
            }
            let color = if state.selected.contains(&idx) {
                [64, 128, 220, 255]
            } else {
                [56, 60, 70, 255]
            };
            items_out
                .primitives
                .push(solid_rect_primitive(vp_rect, color, 20, clip_idx));
        }
        ui.push(ITEMS_NODE_ID, items_out);

        if let Some(content_rect) = state.marquee.content_rect() {
            let raw_vp_rect = Rect::new(
                VIEWPORT_RECT.origin.x + content_rect.origin.x - scroll.x,
                VIEWPORT_RECT.origin.y + content_rect.origin.y - scroll.y,
                content_rect.size.x,
                content_rect.size.y,
            );
            let accent = Color::from_srgb8(0, 120, 212, 255);
            let overlay = emit_marquee_overlay(raw_vp_rect, VIEWPORT_RECT, accent, 1200.0);
            ui.push(OVERLAY_NODE_ID, overlay);
        }
    }
}

fn new_marquee_runtime() -> AppRuntime<MarqueeScrollTestApp> {
    let mut rt = AppRuntime::new(MarqueeScrollTestApp, Vec2::new(WINDOW_W, WINDOW_H));
    rt.set_theme(ThemeKind::Dark);
    rt.frame(1.0 / 60.0);
    rt
}

fn start_active_marquee(rt: &mut AppRuntime<MarqueeScrollTestApp>, start_vp: Vec2, end_vp: Vec2) {
    rt.pointer_move(start_vp);
    rt.pointer_down(start_vp, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    let steps = 4;
    for step in 1..=steps {
        let t = step as f32 / steps as f32;
        let p = start_vp + (end_vp - start_vp) * t;
        rt.pointer_move(p);
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn l2_marquee_deadzone_prevents_activation_below_5dp_and_anchors_at_press_point() {
    let mut rt = new_marquee_runtime();
    let press_vp = Vec2::new(320.0, 90.0);

    rt.pointer_move(press_vp);
    rt.pointer_down(press_vp, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(rt.state().marquee.is_pending());
    assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);

    for offset in [
        Vec2::new(1.5, 1.0),
        Vec2::new(3.0, 2.0),
        Vec2::new(3.0, 3.9),
    ] {
        rt.pointer_move(press_vp + offset);
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state().marquee.is_pending(),
            "offset {offset:?} (<5dp) must remain Pending"
        );
        assert!(!rt.state().marquee.is_active());
        assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);
    }

    let cross_vp = press_vp + Vec2::new(-3.0, 4.0);
    rt.pointer_move(cross_vp);
    rt.frame(1.0 / 60.0);
    assert!(rt.state().marquee.is_active());
    assert!(rt.active_drag_kind().is_marquee_select());
    let expected_anchor = Vec2::new(
        press_vp.x - VIEWPORT_RECT.origin.x,
        press_vp.y - VIEWPORT_RECT.origin.y,
    );
    match rt.state().marquee.phase() {
        MarqueePhase::Active { anchor_content, .. } => {
            assert_eq!(
                anchor_content, expected_anchor,
                "anchor must lock to original press point, not threshold crossing point"
            );
        }
        other => panic!("expected Active phase, got {other:?}"),
    }
}

#[test]
fn l2_edge_autoscroll_wakes_wait_until_and_extends_marquee_to_offscreen_items() {
    let mut rt = new_marquee_runtime();

    let start_vp = Vec2::new(300.0, 90.0);
    let bottom_hotzone_vp = Vec2::new(120.0, VIEWPORT_RECT.max().y - 8.0);
    start_active_marquee(&mut rt, start_vp, bottom_hotzone_vp);

    assert!(rt.state().marquee.is_active());
    let initial_scroll_y = rt.context().scroll_offset(SCROLL_AREA_ID).y;
    let initial_rect = rt
        .state()
        .marquee
        .content_rect()
        .expect("active marquee rect");

    let wake = rt.next_wake_in();
    assert!(
        wake.is_some(),
        "active edge autoscroll in bottom hotzone must schedule WaitUntil wake"
    );
    assert!(
        wake.unwrap() <= Duration::from_millis(16),
        "edge autoscroll wake interval must be <= 16ms, got {:?}",
        wake
    );

    let mut prev_scroll_y = initial_scroll_y;
    for frame_idx in 0..25 {
        let frame_wake = rt.next_wake_in();
        assert!(
            frame_wake.is_some() && frame_wake.unwrap() <= Duration::from_millis(16),
            "frame {frame_idx}: WaitUntil wake must stay armed while scrolling toward bottom"
        );
        rt.frame(0.016);
        let cur_scroll_y = rt.context().scroll_offset(SCROLL_AREA_ID).y;
        assert!(
            cur_scroll_y > prev_scroll_y,
            "frame {frame_idx}: scroll_offset.y must strictly increase ({cur_scroll_y} <= {prev_scroll_y})"
        );
        prev_scroll_y = cur_scroll_y;
    }

    let grown_rect = rt
        .state()
        .marquee
        .content_rect()
        .expect("marquee still active");
    assert!(
        grown_rect.size.y > initial_rect.size.y + 150.0,
        "content marquee height must extend synchronously with scroll: before={initial_rect:?}, after={grown_rect:?}"
    );
    assert!(
        rt.state().selected.iter().any(|&idx| idx >= 6),
        "autoscroll must pull previously off-viewport items (>=6) into selection, got {:?}",
        rt.state().selected
    );

    let top_hotzone_vp = Vec2::new(120.0, VIEWPORT_RECT.origin.y + 8.0);
    rt.pointer_move(top_hotzone_vp);
    let top_wake = rt.next_wake_in();
    assert!(
        top_wake.is_some() && top_wake.unwrap() <= Duration::from_millis(16),
        "top hotzone must schedule WaitUntil wake <= 16ms, got {top_wake:?}"
    );

    let scroll_before_up = rt.context().scroll_offset(SCROLL_AREA_ID).y;
    for _ in 0..10 {
        rt.frame(0.016);
    }
    let scroll_after_up = rt.context().scroll_offset(SCROLL_AREA_ID).y;
    assert!(
        scroll_after_up < scroll_before_up,
        "top hotzone autoscroll must decrease scroll_offset.y ({scroll_after_up} >= {scroll_before_up})"
    );
}

#[test]
fn l2_stationary_pointer_live_modifier_switching_updates_context_and_mode() {
    let mut rt = new_marquee_runtime();
    rt.state_mut().selected = vec![0, 2];

    start_active_marquee(&mut rt, Vec2::new(300.0, 85.0), Vec2::new(100.0, 165.0));
    assert_eq!(rt.state().marquee.mode(), Some(MarqueeMode::Replace));
    assert_eq!(rt.state().selected, vec![0, 1]);

    let shift_only = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    rt.key(AppKey::CapsLock, true, shift_only);
    assert_eq!(rt.context().modifiers(), shift_only);
    assert_eq!(rt.state().marquee.mode(), Some(MarqueeMode::Add));
    assert_eq!(rt.state().selected, vec![0, 1, 2]);

    let ctrl_and_shift = Modifiers {
        ctrl: true,
        shift: true,
        ..Modifiers::default()
    };
    rt.key(AppKey::CapsLock, true, ctrl_and_shift);
    assert_eq!(rt.context().modifiers(), ctrl_and_shift);
    assert_eq!(rt.state().marquee.mode(), Some(MarqueeMode::Toggle));
    assert_eq!(rt.state().selected, vec![1, 2]);

    let all_mods = Modifiers {
        alt: true,
        ctrl: true,
        shift: true,
        meta: false,
    };
    rt.key(AppKey::CapsLock, true, all_mods);
    assert_eq!(rt.context().modifiers(), all_mods);
    assert_eq!(rt.state().marquee.mode(), Some(MarqueeMode::Subtract));
    assert_eq!(rt.state().selected, vec![2]);

    rt.key(AppKey::CapsLock, false, Modifiers::default());
    assert_eq!(rt.context().modifiers(), Modifiers::default());
    assert_eq!(rt.state().marquee.mode(), Some(MarqueeMode::Replace));
    assert_eq!(rt.state().selected, vec![0, 1]);
}

#[derive(Copy, Clone, Debug)]
enum InterruptKind {
    EscapeKey,
    RightClick,
    WindowBlur,
    CaptureLost,
}

fn assert_interrupt_rolls_back_and_blocks_late_commit(kind: InterruptKind) {
    let mut rt = new_marquee_runtime();
    rt.state_mut().selected = vec![3];

    let hotzone_pos = Vec2::new(100.0, VIEWPORT_RECT.max().y - 8.0);
    start_active_marquee(&mut rt, Vec2::new(300.0, 90.0), hotzone_pos);
    assert!(rt.state().marquee.is_active());
    assert!(rt.edge_autoscroll().is_some());
    assert!(rt.active_drag_kind().is_marquee_select());
    assert_ne!(rt.state().selected, vec![3]);

    match kind {
        InterruptKind::EscapeKey => {
            rt.key(AppKey::Escape, true, Modifiers::default());
        }
        InterruptKind::RightClick => {
            rt.pointer_down(hotzone_pos, PointerButton::Right);
        }
        InterruptKind::WindowBlur => {
            rt.set_window_focused(false);
        }
        InterruptKind::CaptureLost => {
            rt.cancel_pointer();
        }
    }
    rt.frame(1.0 / 60.0);

    assert!(
        rt.state().marquee.is_idle(),
        "{kind:?}: marquee must reset to Idle"
    );
    assert_eq!(
        rt.state().selected,
        vec![3],
        "{kind:?}: selection must roll back to pre-drag baseline"
    );
    assert_eq!(
        rt.edge_autoscroll(),
        None,
        "{kind:?}: edge autoscroll lease must be cleared"
    );
    assert_eq!(
        rt.next_wake_in(),
        None,
        "{kind:?}: WaitUntil wake must stop after interrupt"
    );
    assert_eq!(
        rt.active_drag_kind(),
        ActiveDragKind::None,
        "{kind:?}: ActiveDragKind must return to None"
    );
    assert_eq!(rt.state().commit_count, 0);

    rt.pointer_move(Vec2::new(80.0, 200.0));
    rt.pointer_up(Vec2::new(80.0, 200.0), PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert!(rt.state().marquee.is_idle());
    assert_eq!(rt.state().selected, vec![3]);
    assert_eq!(
        rt.state().commit_count,
        0,
        "{kind:?}: late pointer_up after interrupt must not commit"
    );
}

#[test]
fn l2_interrupt_escape_rolls_back_and_clears_lease_and_lock() {
    assert_interrupt_rolls_back_and_blocks_late_commit(InterruptKind::EscapeKey);
}

#[test]
fn l2_interrupt_right_click_rolls_back_and_clears_lease_and_lock() {
    assert_interrupt_rolls_back_and_blocks_late_commit(InterruptKind::RightClick);
}

#[test]
fn l2_interrupt_window_blur_rolls_back_and_clears_lease_and_lock() {
    assert_interrupt_rolls_back_and_blocks_late_commit(InterruptKind::WindowBlur);
}

#[test]
fn l2_interrupt_capture_lost_rolls_back_and_clears_lease_and_lock() {
    assert_interrupt_rolls_back_and_blocks_late_commit(InterruptKind::CaptureLost);
}

#[test]
fn l2_release_outside_viewport_commits_selection_cleanly() {
    let mut rt = new_marquee_runtime();
    start_active_marquee(&mut rt, Vec2::new(300.0, 90.0), Vec2::new(100.0, 170.0));
    assert!(rt.state().marquee.is_active());

    let outside_vp = Vec2::new(-40.0, 210.0);
    rt.pointer_move(outside_vp);
    rt.frame(1.0 / 60.0);
    let preview = rt.state().selected.clone();
    assert!(!preview.is_empty());

    rt.pointer_up(outside_vp, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert!(rt.state().marquee.is_idle());
    assert_eq!(rt.state().commit_count, 1);
    assert_eq!(rt.state().selected, preview);
    assert_eq!(rt.edge_autoscroll(), None);
    assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);
}

#[test]
fn l2_process_level_drag_exclusivity_blocks_drop_docking_and_middle_autoscroll() {
    let mut arb = DragSessionArbitrator::new();
    let w0 = WindowId::new(0);
    assert!(arb.allows_file_drop_zone());
    assert!(arb.allows_workspace_docking());
    assert!(arb.allows_middle_auto_scroll());

    arb.begin_marquee_select(w0, SCROLL_AREA_ID)
        .expect("begin marquee select");
    assert_eq!(
        arb.active(),
        ActiveDragKind::MarqueeSelect {
            window_id: w0,
            region_id: SCROLL_AREA_ID,
        }
    );
    assert!(!arb.allows_file_drop_zone());
    assert!(!arb.allows_workspace_docking());
    assert!(!arb.allows_middle_auto_scroll());

    assert!(
        arb.try_begin(ActiveDragKind::TabDrag {
            source_window: w0,
            slot_id: SlotId::new(1),
            duplicate: false,
        })
        .is_err()
    );
    assert!(!arb.finish_marquee_select(w0, SCROLL_AREA_ID + 1));
    assert!(arb.finish_marquee_select(w0, SCROLL_AREA_ID));
    assert_eq!(arb.active(), ActiveDragKind::None);

    let mut rt = new_marquee_runtime();
    start_active_marquee(&mut rt, Vec2::new(320.0, 100.0), Vec2::new(140.0, 200.0));
    assert!(rt.active_drag_kind().is_marquee_select());
    assert!(!rt.drag_arbitrator().allows_file_drop_zone());
    assert!(!rt.drag_arbitrator().allows_workspace_docking());
    assert!(!rt.drag_arbitrator().allows_middle_auto_scroll());

    rt.pointer_down(Vec2::new(200.0, 180.0), PointerButton::Middle);
    rt.frame(1.0 / 60.0);
    assert!(
        !rt.is_auto_scrolling(),
        "middle-button auto-scroll must be blocked while MarqueeSelect is active"
    );
}

#[test]
fn l2_generic_data_table_marquee_regression_row_click_scroll_anchor_modifiers_and_cancel() {
    let columns = vec![
        DataColumnSpec::new("id", "ID", 80.0),
        DataColumnSpec::new("name", "Name", 160.0),
    ];
    let rows: Vec<Vec<String>> = (0..12)
        .map(|i| vec![format!("{i:02}"), format!("Item-{i:02}")])
        .collect();

    let mut short_desc =
        GenericDataTableDesc::new(Rect::new(0.0, 0.0, 400.0, 320.0), columns.clone(), 8)
            .with_rows(rows[..3].to_vec());
    let mut state = GenericDataTableState::new();
    let body = short_desc.body_rect();

    let row0_pos = Vec2::new(body.origin.x + 40.0, body.origin.y + 10.0);
    let ev =
        state.handle_pointer_press_with_modifiers(&mut short_desc, row0_pos, false, false, false);
    assert_eq!(
        ev,
        Some(DataTableEvent::SelectionChanged {
            selected_rows: vec![0]
        })
    );
    assert!(!state.is_marquee_pending());
    assert!(!state.is_marquee_active());
    let _ = state.handle_pointer_move_with_modifiers(
        &mut short_desc,
        row0_pos + Vec2::new(40.0, 60.0),
        false,
        false,
        false,
    );
    assert!(!state.is_marquee_active());

    let mut long_desc =
        GenericDataTableDesc::new(Rect::new(0.0, 0.0, 400.0, 240.0), columns, 5).with_rows(rows);
    let long_body = long_desc.body_rect();
    let mut table_state = GenericDataTableState::new();
    table_state.selected_rows = vec![0, 4];

    let start_vp = Vec2::new(long_body.origin.x + 20.0, long_body.origin.y + 12.0);
    table_state.begin_marquee(&long_desc, start_vp, MarqueeMode::Replace);
    assert!(table_state.is_marquee_pending());

    let drag_vp = Vec2::new(long_body.origin.x + 120.0, long_body.origin.y + 80.0);
    let _ = table_state.handle_pointer_move_with_modifiers(
        &mut long_desc,
        drag_vp,
        false,
        false,
        false,
    );
    assert!(table_state.is_marquee_active());
    let anchor_before = match table_state.marquee_session().phase() {
        MarqueePhase::Active { anchor_content, .. } => anchor_content,
        other => panic!("expected Active marquee, got {other:?}"),
    };

    table_state.scroll_offset_y = 96.0;
    let _ = table_state.sync_marquee_after_scroll(&long_desc, drag_vp);
    let anchor_after = match table_state.marquee_session().phase() {
        MarqueePhase::Active { anchor_content, .. } => anchor_content,
        other => panic!("expected Active marquee after scroll, got {other:?}"),
    };
    assert_eq!(
        anchor_after, anchor_before,
        "marquee anchor in content space must not drift after scrolling"
    );
    assert!(
        table_state.selected_rows.contains(&5),
        "scrolled marquee must extend to cover newly revealed row 5, got {:?}",
        table_state.selected_rows
    );

    let _ = table_state.update_marquee_modifiers(&long_desc, true, false, false);
    assert_eq!(
        table_state.marquee_session().mode(),
        Some(MarqueeMode::Subtract)
    );
    assert!(table_state.selected_rows.is_empty());

    let _ = table_state.update_marquee_modifiers(&long_desc, false, false, true);
    assert_eq!(table_state.marquee_session().mode(), Some(MarqueeMode::Add));
    assert!(table_state.selected_rows.contains(&0));
    assert!(table_state.selected_rows.contains(&4));

    let cancel_ev = table_state.cancel_marquee();
    assert!(table_state.marquee_session().is_idle());
    assert_eq!(table_state.selected_rows, vec![0, 4]);
    assert_eq!(
        cancel_ev,
        Some(DataTableEvent::SelectionChanged {
            selected_rows: vec![0, 4]
        })
    );
}

#[cfg(feature = "offscreen-test")]
#[test]
fn l3_offscreen_marquee_diff_viewport_clip_and_cancel_cleanup() {
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};

    let mut harness =
        match OffscreenTestHarness::try_new(MarqueeScrollTestApp, WINDOW_W as u32, WINDOW_H as u32)
        {
            Ok(h) => h.with_on_before_render(|rt| {
                rt.set_theme(ThemeKind::Dark);
            }),
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping L3 marquee offscreen test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

    let baseline = harness
        .render_frame(1.0 / 60.0)
        .expect("render baseline frame");

    {
        let rt = harness.runtime_mut();
        let start_vp = Vec2::new(320.0, 110.0);
        let end_vp = Vec2::new(500.0, 260.0);
        rt.pointer_move(start_vp);
        rt.pointer_down(start_vp, PointerButton::Left);
        for step in 1..=4 {
            let t = step as f32 / 4.0;
            rt.pointer_move(start_vp + (end_vp - start_vp) * t);
        }
        assert!(rt.state().marquee.is_active());
    }
    let with_marquee = harness
        .render_frame(1.0 / 60.0)
        .expect("render active marquee frame");

    let mut interior_changed_pixels = 0usize;
    for y in 120..250u32 {
        for x in 330..490u32 {
            let i = ((y * baseline.width + x) * 4) as usize;
            let diff = baseline.rgba[i]
                .abs_diff(with_marquee.rgba[i])
                .max(baseline.rgba[i + 1].abs_diff(with_marquee.rgba[i + 1]))
                .max(baseline.rgba[i + 2].abs_diff(with_marquee.rgba[i + 2]));
            if diff >= 8 {
                interior_changed_pixels += 1;
            }
        }
    }
    assert!(
        interior_changed_pixels > 10_000,
        "marquee interior must show clear pixel diff from baseline, changed={interior_changed_pixels}"
    );

    let mut border_accent_hits = 0usize;
    for x in 335..485u32 {
        for y in 109..=112u32 {
            let i = ((y * with_marquee.width + x) * 4) as usize;
            let r = with_marquee.rgba[i];
            let b = with_marquee.rgba[i + 2];
            if b > r.saturating_add(40) && b >= 120 {
                border_accent_hits += 1;
                break;
            }
        }
    }
    assert!(
        border_accent_hits > 100,
        "marquee border must render close to accent color, accent_hits={border_accent_hits}"
    );

    {
        let rt = harness.runtime_mut();
        rt.pointer_move(Vec2::new(-30.0, 10.0));
        assert!(rt.state().marquee.is_active());
    }
    let clipped_frame = harness
        .render_frame(1.0 / 60.0)
        .expect("render clipped marquee frame");

    let mut max_toolbar_diff = 0u8;
    for y in 0..60u32 {
        for x in 0..clipped_frame.width {
            let i = ((y * clipped_frame.width + x) * 4) as usize;
            for c in 0..3 {
                max_toolbar_diff =
                    max_toolbar_diff.max(baseline.rgba[i + c].abs_diff(clipped_frame.rgba[i + c]));
            }
        }
    }
    assert_eq!(
        max_toolbar_diff, 0,
        "marquee must never bleed into top toolbar outside viewport clip"
    );

    {
        let rt = harness.runtime_mut();
        rt.key(AppKey::Escape, true, Modifiers::default());
        assert!(rt.state().marquee.is_idle());
    }
    let after_escape = harness
        .render_frame(1.0 / 60.0)
        .expect("render after Escape cleanup");

    let mut max_blank_diff_after_esc = 0u8;
    for y in 65..350u32 {
        for x in 300..590u32 {
            let i = ((y * baseline.width + x) * 4) as usize;
            for c in 0..3 {
                max_blank_diff_after_esc = max_blank_diff_after_esc
                    .max(baseline.rgba[i + c].abs_diff(after_escape.rgba[i + c]));
            }
        }
    }
    assert_eq!(
        max_blank_diff_after_esc, 0,
        "Escape cancel must leave zero visual residue in blank viewport region"
    );

    {
        let rt = harness.runtime_mut();
        start_active_marquee(rt, Vec2::new(320.0, 110.0), Vec2::new(500.0, 260.0));
        assert!(rt.state().marquee.is_active());
    }
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render second active marquee");
    {
        let rt = harness.runtime_mut();
        rt.cancel_pointer();
        assert!(rt.state().marquee.is_idle());
    }
    let after_cancel_pointer = harness
        .render_frame(1.0 / 60.0)
        .expect("render after cancel_pointer cleanup");

    let mut max_blank_diff_after_cancel = 0u8;
    for y in 65..350u32 {
        for x in 300..590u32 {
            let i = ((y * baseline.width + x) * 4) as usize;
            for c in 0..3 {
                max_blank_diff_after_cancel = max_blank_diff_after_cancel
                    .max(baseline.rgba[i + c].abs_diff(after_cancel_pointer.rgba[i + c]));
            }
        }
    }
    assert_eq!(
        max_blank_diff_after_cancel, 0,
        "cancel_pointer must leave zero visual residue in blank viewport region"
    );
}
