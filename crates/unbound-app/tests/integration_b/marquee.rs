//! 框选与四向边缘自动滚动独立四层零假绿回归套件（#526 / 父 Spec #522）。
//!
//! 覆盖：
//! - **L1 契约与边界**：平台 `CaptureLost` 判定、`MarqueeMode` 严格优先级、
//!   `5dp` 死区与真实按下点锚定、二维内容坐标投影与双轴滚动裁剪、
//!   严格正面积相交判定与 `compute_edge_autoscroll_2d` 轴掩码/二次缓入/出界封顶曲线；
//! - **L2 无头全链路真实交互**（穿透 `AppRuntime` + `InputRouter`）：
//!   死区起拖、边缘自动滚动 `next_wake_in()` 唤醒反假绿断言、静止切换修饰键、
//!   `Esc` / 右键 / 失焦 / `cancel_pointer` 四类异常中断回滚与防误提交、
//!   窗口外松开正常提交、进程级拖拽互斥（含中键自动滚动禁用）与 `GenericDataTableState` 回归；
//! - **L3 离屏 GPU 像素级验证**（`#[cfg(feature = "offscreen-test")]`）：
//!   正向双帧差分 + 强调色描边校验、负向工具栏视口裁剪（最大差值 `0`）、
//!   负向 `Esc` / `cancel_pointer` 取消清理（零残留）。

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

// ============================================================================
// L1：契约与边界测试
// ============================================================================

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

    // 欧氏距离 < 5dp：保持 Pending，不得激活。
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

    // 恰好 5.0dp（3-4-5 直角三角形）：立即晋升 Active，且锚点严格锁定真实按下点。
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

    // 向左上方反向拖拽也应输出非负宽高的规范化矩形，且锚点不变。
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

    // 在双轴初始滚动偏移 (100, 150) 下从视口 (120, 140) 按下并拖至 (260, 230)。
    let scroll_start = Vec2::new(100.0, 150.0);
    let p0_vp = Vec2::new(120.0, 140.0);
    let p0_content = Vec2::new(
        p0_vp.x - viewport.origin.x + scroll_start.x,
        p0_vp.y - viewport.origin.y + scroll_start.y,
    );
    assert_eq!(p0_content, Vec2::new(200.0, 230.0));

    session.begin_pending(p0_vp, p0_content, MarqueeMode::Replace);

    // 滚动发生双轴位移后，指针仍在视口内，但内容终点落在更远的二维坐标。
    let scroll_after = Vec2::new(280.0, 360.0);
    let p1_vp = Vec2::new(310.0, 250.0);
    let p1_content = Vec2::new(
        p1_vp.x - viewport.origin.x + scroll_after.x,
        p1_vp.y - viewport.origin.y + scroll_after.y,
    );
    assert_eq!(p1_content, Vec2::new(570.0, 550.0));
    assert!(session.update_pointer(p1_vp, p1_content, MarqueeMode::Replace));

    // 内容矩形应横跨 [200..570] x [230..550]。
    assert_eq!(
        session.content_rect(),
        Some(Rect::new(200.0, 230.0, 370.0, 320.0))
    );

    // 在 scroll_after = (280, 360) 下投影到视口：
    // raw_x0 = 20 + 200 - 280 = -60 (裁剪至 20)
    // raw_y0 = 60 + 230 - 360 = -70 (裁剪至 60)
    // raw_x1 = 20 + 570 - 280 = 310 (在 320 内)
    // raw_y1 = 60 + 550 - 360 = 250 (在 260 内)
    let projected = session
        .viewport_rect(viewport, scroll_after)
        .expect("marquee should be partially visible");
    assert_eq!(projected, Rect::new(20.0, 60.0, 290.0, 190.0));

    // 当滚动使选区部分超出右边界与下边界时严格裁剪至视口内。
    // scroll = (100, 150) => raw_x = [120, 490] -> [120, 320], raw_y = [140, 460] -> [140, 260]。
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

    // 部分超出右下边界：scroll = (100, 150) => raw_x=[120, 490] clip=[120, 320], raw_y=[140, 460] clip=[140, 260]
    assert_eq!(
        session.viewport_rect(viewport, Vec2::new(100.0, 150.0)),
        Some(Rect::new(120.0, 140.0, 200.0, 120.0))
    );

    // 完全在视口右侧外（raw_x0 >= vp_max.x）
    assert_eq!(
        session.viewport_rect(viewport, Vec2::new(-200.0, 200.0)),
        None
    );
    // 完全在视口左侧外（raw_x1 <= vp_min.x）
    assert_eq!(
        session.viewport_rect(viewport, Vec2::new(600.0, 200.0)),
        None
    );
    // 完全在视口下方外（raw_y0 >= vp_max.y）
    assert_eq!(session.viewport_rect(viewport, Vec2::new(200.0, 0.0)), None);
    // 完全在视口上方外（raw_y1 <= vp_min.y）
    assert_eq!(
        session.viewport_rect(viewport, Vec2::new(200.0, 600.0)),
        None
    );
}

#[test]
fn l1_strict_positive_area_intersection_and_hit_items() {
    let base = Rect::new(100.0, 100.0, 80.0, 60.0);

    // 0px 贴边（四条边与四角）必须返回 false。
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

    // 零宽、零高、负尺寸矩形即使落在内部也必须返回 false。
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

    // 正面积重叠返回 true。
    assert!(rects_strictly_intersect(
        base,
        Rect::new(179.5, 159.5, 20.0, 20.0)
    ));
    assert!(rects_strictly_intersect(
        base,
        Rect::new(110.0, 110.0, 20.0, 20.0)
    ));

    let items = [
        Rect::new(180.0, 100.0, 50.0, 50.0), // 0: 贴右边
        Rect::new(120.0, 120.0, 0.0, 20.0),  // 1: 零宽
        Rect::new(150.0, 140.0, 50.0, 50.0), // 2: 正面积重叠
        Rect::new(10.0, 10.0, 30.0, 30.0),   // 3: 完全相离
        Rect::new(90.0, 90.0, 20.0, 20.0),   // 4: 左上角正面积重叠
    ];
    assert_eq!(hit_items_strict(base, &items), vec![2, 4]);
    assert!(hit_items_strict(Rect::new(100.0, 100.0, 0.0, 50.0), &items).is_empty());
}

#[test]
fn l1_edge_autoscroll_2d_axis_mask_quadratic_ease_and_outer_cap() {
    let viewport = Rect::new(0.0, 60.0, 400.0, 300.0); // x in [0, 400], y in [60, 360]
    let cfg = EdgeAutoScrollConfig::default();
    assert!((cfg.edge_margin_dp - 36.0).abs() < 1e-6);
    assert!((cfg.min_speed_dp_s - 120.0).abs() < 1e-6);
    assert!((cfg.inner_max_speed_dp_s - 1600.0).abs() < 1e-6);
    assert!((cfg.outer_max_speed_dp_s - 3200.0).abs() < 1e-6);

    // 1. 纯垂直轴必须严格屏蔽横轴（即使指针在左右热区甚至越界，x 恒为 0.0）。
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

    // 2. 内热区二次缓入单调递增（120..=1600 dp/s）。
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
    // 中点 ratio = 0.5 => 120 + (1600 - 120) * 0.25 = 490 dp/s（验证二次曲线而非线性）。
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

    // 3. 出界渐进加速且严格封顶 3200 dp/s。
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

    // 顶部越界对称负向封顶 -3200 dp/s。
    let top_far = compute_edge_autoscroll_velocity_2d(
        viewport,
        Vec2::new(200.0, -100.0),
        EdgeScrollAxes::VERTICAL,
        &cfg,
    )
    .y;
    assert!((top_far + 3200.0).abs() < 1e-3);

    // 4. dt <= 0 或 NONE 轴返回零向量。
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

// ============================================================================
// L2 & L3 共享真实可交互滚动视图 Application
// ============================================================================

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
        // 1. 顶部工具栏（深灰纯色，供 L3 负向视口裁剪验证零溢出）。
        let mut tb = WidgetOutput::default();
        tb.primitives.push(solid_rect_primitive(
            TOOLBAR_RECT,
            [36, 40, 48, 255],
            10,
            unbound_gpu::CLIP_NONE,
        ));
        ui.push(TOOLBAR_NODE, tb);

        // 2. 可滚动内容视口空白背景（挂载交互命中区，注册真实垂直 ScrollableArea）。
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

        // 3. 虚拟条目（严格裁剪至视口内并随 scroll_offset 平移）。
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

        // 4. 活跃框选叠加层：传入未预先预裁的投影矩形，验证 emit_marquee_overlay 自身视口裁剪！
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

/// 通过真实视口指针事件序列从空白区起拖并拉出活跃选框（严禁使用原子 drag()）。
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

// ============================================================================
// L2：无头全链路真实交互测试（穿透 AppRuntime + InputRouter）
// ============================================================================

#[test]
fn l2_marquee_deadzone_prevents_activation_below_5dp_and_anchors_at_press_point() {
    let mut rt = new_marquee_runtime();
    let press_vp = Vec2::new(320.0, 90.0);

    rt.pointer_move(press_vp);
    rt.pointer_down(press_vp, PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(rt.state().marquee.is_pending());
    assert_eq!(rt.active_drag_kind(), ActiveDragKind::None);

    // 逐步移动 < 5dp：不得起框、不得占用拖拽仲裁槽位。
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

    // 跨越 5dp（3-4-5 = 5.0dp）后起框，且锚点严格等于真实按下点。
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

    // 从第 0 项右侧空白区按下并向左下拖入底部 36dp 热区（y = 352.0，距底边 360.0 仅 8dp）。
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

    // 保持指针完全静止！推进时钟前必须显式断言 next_wake_in() 存在且 <= 16ms（反假绿铁律）。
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

    // 指针静止不动，按 16ms 步进多帧，验证 scroll_offset 持续增长且选区同步拉长覆盖视口外条目。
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

    // 将指针移入顶部 36dp 热区（y = 68.0，距顶边 60.0 仅 8dp）并保持静止，验证反向回滚与唤醒。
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
    // 预置基线选集：[0, 2]
    rt.state_mut().selected = vec![0, 2];

    // 拉框覆盖条目 0 和条目 1（content y: 20..60 和 80..120 => viewport y: 80..120 和 140..180）。
    start_active_marquee(&mut rt, Vec2::new(300.0, 85.0), Vec2::new(100.0, 165.0));
    assert_eq!(rt.state().marquee.mode(), Some(MarqueeMode::Replace));
    assert_eq!(rt.state().selected, vec![0, 1]);

    // 以下全程不发送任何 pointer_move，仅切换修饰键！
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
    // 基线 [0, 2] 与命中 [0, 1] 异或 => [1, 2]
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
    // 基线 [0, 2] 减去命中 [0, 1] => [2]
    assert_eq!(rt.state().selected, vec![2]);

    // 松开全部修饰键回归 Replace。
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

    // 拖入底部热区，确保选框活跃、选集已预览变更、边缘自滚租约已武装、仲裁锁已占用。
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

    // 后续残留的 pointer_move 与 pointer_up 绝不得误提交或篡改选集。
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

    // 拖出窗口/视口外部再抬起左键：必须正常提交选区并清理状态。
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
    // 1. 仲裁器状态机直接契约验证。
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

    // 框选期间禁止开启其他拖拽会话。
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

    // 2. AppRuntime 真实交互验证：框选激活期间禁用文件投放、工作区停靠，且中键按下无法启动中键自滚。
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

    // 足够高的表格，先只放 3 行测试底部空白区起框，再放 12 行测试滚动锚点不漂移。
    let mut short_desc =
        GenericDataTableDesc::new(Rect::new(0.0, 0.0, 400.0, 320.0), columns.clone(), 8)
            .with_rows(rows[..3].to_vec());
    let mut state = GenericDataTableState::new();
    let body = short_desc.body_rect();

    // 1. 点击数据行 0：仅选中该行，绝不误启框选（即使随后移动指针）。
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

    // 2. 在数据行下方的空白区按下并拖出选框，验证滚动后锚点不漂移。
    let mut long_desc =
        GenericDataTableDesc::new(Rect::new(0.0, 0.0, 400.0, 240.0), columns, 5).with_rows(rows);
    let long_body = long_desc.body_rect();
    let mut table_state = GenericDataTableState::new();
    table_state.selected_rows = vec![0, 4];

    let start_vp = Vec2::new(long_body.origin.x + 20.0, long_body.origin.y + 12.0);
    table_state.begin_marquee(&long_desc, start_vp, MarqueeMode::Replace);
    assert!(table_state.is_marquee_pending());

    // 跨越 5dp 死区，覆盖行 0..=2。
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

    // 模拟边缘自动滚动：scroll_offset_y 增加 96.0（3 行高度），指针视口坐标不动。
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

    // 3. 修饰键实时切换：Alt (Subtract) / Ctrl (Toggle) / Shift (Add)。
    let _ = table_state.update_marquee_modifiers(&long_desc, true, false, false);
    assert_eq!(
        table_state.marquee_session().mode(),
        Some(MarqueeMode::Subtract)
    );
    // 基线 [0, 4] 全部被当前选框命中 => 减去后为空。
    assert!(table_state.selected_rows.is_empty());

    let _ = table_state.update_marquee_modifiers(&long_desc, false, false, true);
    assert_eq!(table_state.marquee_session().mode(), Some(MarqueeMode::Add));
    assert!(table_state.selected_rows.contains(&0));
    assert!(table_state.selected_rows.contains(&4));

    // 4. cancel_marquee 必须重置状态并无损回滚至起拖前基线 [0, 4]。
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

// ============================================================================
// L3：离屏 GPU 像素级验证（需开启 offscreen-test 特性）
// ============================================================================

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

    // Frame 0：拖拽前基线帧。
    let baseline = harness
        .render_frame(1.0 / 60.0)
        .expect("render baseline frame");

    // 1. 正向双帧差分：在右侧空白视口区拉出选框 (320, 110) -> (500, 260)。
    // 注：不提前调用 rt.frame() 消费脏标记，交由 harness.render_frame() 统一完成场景 diff 与 GPU 上传。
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

    // 验证选框边框像素接近蓝色强调色（B 通道明显高于基线且 B > R）。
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

    // 2. 负向视口裁剪：将选框向上拖进顶部工具栏 (y = 10 < 60) 且向左越界 (x = -30 < 0)，
    // 断言工具栏区域 (y: 0..60, x: 0..600) 最大像素差值严格为 0。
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

    // 3. 负向清理验证：Esc 取消后重绘，空白区域像素必须完全恢复基线（零残留）。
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

    // 再做一次 cancel_pointer() 清理验证。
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
