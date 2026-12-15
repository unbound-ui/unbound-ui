//! L1/L2 集成测试：有状态手势会话状态机、语义锚点解析、确定性虚拟时钟、租约超时与物理抢占。

use unbound_app::{
    AppEvent, AppKey, Application, ClockMode, DirtyFlags, DragDiagnosticsSnapshot, EventOutcome,
    GestureCancelReason, GesturePointerButton, GestureSessionError, HeadlessTestHarness, Modifiers,
    SemanticAnchor, SemanticAnchorTarget, StagedGestureAction, VIRTUAL_FRAME_DT_SECS,
    resolve_anchor_point,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::button::emit_button;
use unbound_widgets::{ButtonDesc, WidgetOutput};

const SOURCE_NODE: u64 = 101;
const TARGET_NODE: u64 = 202;

#[derive(Default)]
struct GestureProbeApp;

struct GestureProbeState {
    pointer_downs: Vec<(Option<u64>, Vec2, PointerButton)>,
    pointer_ups: Vec<(Option<u64>, Vec2, PointerButton)>,
    drag_starts: Vec<(u64, Vec2)>,
    drag_moves: Vec<(u64, Vec2)>,
    drag_ends: Vec<(u64, Vec2)>,
    wheels: Vec<(Option<u64>, Vec2)>,
    keys: Vec<(AppKey, bool, Modifiers)>,
    tick_count: usize,
    accumulated_dt: f64,
    transient_preview_active: bool,
}

impl Application for GestureProbeApp {
    type State = GestureProbeState;

    fn init(&mut self, _ctx: &mut unbound_app::AppContext) -> Self::State {
        GestureProbeState {
            pointer_downs: Vec::new(),
            pointer_ups: Vec::new(),
            drag_starts: Vec::new(),
            drag_moves: Vec::new(),
            drag_ends: Vec::new(),
            wheels: Vec::new(),
            keys: Vec::new(),
            tick_count: 0,
            accumulated_dt: 0.0,
            transient_preview_active: false,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut unbound_app::AppContext,
    ) -> EventOutcome {
        let dirty = match event {
            AppEvent::PointerDown {
                pos,
                target,
                button,
                ..
            } => {
                state.pointer_downs.push((target, pos, button));
                DirtyFlags::PAINT
            }
            AppEvent::PointerUp {
                pos,
                target,
                button,
            } => {
                state.pointer_ups.push((target, pos, button));
                state.transient_preview_active = false;
                DirtyFlags::PAINT
            }
            AppEvent::DragStart { node, pos, .. } => {
                state.drag_starts.push((node, pos));
                state.transient_preview_active = true;
                DirtyFlags::PAINT
            }
            AppEvent::Drag { node, pos, .. } => {
                state.drag_moves.push((node, pos));
                state.transient_preview_active = true;
                DirtyFlags::PAINT
            }
            AppEvent::DragEnd { node, pos, .. } => {
                state.drag_ends.push((node, pos));
                state.transient_preview_active = false;
                DirtyFlags::PAINT
            }
            AppEvent::Wheel { delta, target, .. } => {
                state.wheels.push((target, delta));
                DirtyFlags::PAINT
            }
            AppEvent::Key {
                key,
                pressed,
                modifiers,
            } => {
                state.keys.push((key, pressed, modifiers));
                if pressed && key == AppKey::Escape {
                    state.transient_preview_active = false;
                }
                DirtyFlags::PAINT
            }
            AppEvent::Tick { dt } => {
                state.tick_count += 1;
                state.accumulated_dt += f64::from(dt);
                DirtyFlags::NONE
            }
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn view(&mut self, _state: &Self::State, view: &mut unbound_app::ViewBuilder) {
        let src_desc = ButtonDesc::new(Rect::new(40.0, 40.0, 160.0, 48.0), "SourceTab");
        let src_ctrl = view.ctx.control_state(SOURCE_NODE, false, false);
        let src_out: WidgetOutput = emit_button(SOURCE_NODE, &src_desc, src_ctrl, &mut []);
        view.push(SOURCE_NODE, src_out);

        let dst_desc = ButtonDesc::new(Rect::new(360.0, 200.0, 240.0, 120.0), "TargetPane");
        let dst_ctrl = view.ctx.control_state(TARGET_NODE, false, false);
        let dst_out: WidgetOutput = emit_button(TARGET_NODE, &dst_desc, dst_ctrl, &mut []);
        view.push(TARGET_NODE, dst_out);
    }
}

fn new_harness() -> HeadlessTestHarness<GestureProbeApp> {
    let mut harness = HeadlessTestHarness::new(GestureProbeApp, 800, 600);
    // 先构建首帧以生成语义树与真实命中区域。
    let _ = harness.step_frame(0.0);
    harness
}

#[test]
fn staged_gesture_full_lifecycle_routes_through_app_runtime_and_preserves_transient_state() {
    let mut harness = new_harness();

    // 1. Begin：在源节点中心按下左键。
    let begin = harness
        .gesture_begin(SemanticAnchorTarget::node(SOURCE_NODE))
        .expect("begin gesture on source node");
    let session_id = begin.session_id.clone().expect("session_id allocated");
    assert!(harness.gesture_manager().is_active());
    assert_eq!(harness.runtime().state().pointer_downs.len(), 1);
    assert_eq!(
        harness.runtime().state().pointer_downs[0].0,
        Some(SOURCE_NODE)
    );

    // 2. Move：平滑移动至目标节点右侧边缘锚点，应真实触发 DragStart 与 Drag。
    let moved = harness
        .gesture_move(
            SemanticAnchorTarget::node_anchor(TARGET_NODE, SemanticAnchor::RightEdge),
            6,
        )
        .expect("move gesture to target right edge");
    assert_eq!(moved.session_id.as_deref(), Some(session_id.as_str()));
    assert_eq!(moved.frames_stepped, 6);
    assert!(!harness.runtime().state().drag_starts.is_empty());
    assert!(!harness.runtime().state().drag_moves.is_empty());
    assert!(harness.runtime().state().transient_preview_active);

    // 3. Hover：按确定性虚拟时钟推进 500ms（30 帧），不松手、不 sleep。
    let ticks_before_hover = harness.runtime().state().tick_count;
    let hovered = harness.gesture_hover(500).expect("hover 500ms");
    assert_eq!(hovered.frames_stepped, 30);
    assert_eq!(
        harness.runtime().state().tick_count - ticks_before_hover,
        30
    );
    assert!(harness.runtime().state().transient_preview_active);

    // 4. Modifier + Key + Wheel：切换 Alt 修饰键、发 Tab 按键与滚轮增量。
    let modded = harness
        .gesture_modifier(Modifiers {
            alt: true,
            ctrl: false,
            shift: false,
            meta: false,
        })
        .expect("set alt modifier");
    assert!(modded.snapshot.modifiers.alt);

    let _ = harness.gesture_key("Tab", true).expect("press Tab");
    assert!(
        harness
            .runtime()
            .state()
            .keys
            .iter()
            .any(|(k, pressed, m)| *k == AppKey::Tab && *pressed && m.alt)
    );

    let _ = harness
        .gesture_wheel(0.0, -120.0)
        .expect("wheel during gesture");
    assert!(!harness.runtime().state().wheels.is_empty());

    // 5. Status 与 drag_snapshot：严格只读采样，不结束手势也不推进帧或抹掉瞬态预览。
    let ticks_before_status = harness.runtime().state().tick_count;
    let ups_before_status = harness.runtime().state().pointer_ups.len();
    let status = harness.gesture_status();
    let snap = harness.drag_snapshot();
    assert_eq!(status.frames_stepped, 0);
    assert_eq!(harness.runtime().state().tick_count, ticks_before_status);
    assert_eq!(
        harness.runtime().state().pointer_ups.len(),
        ups_before_status
    );
    assert!(harness.gesture_manager().is_active());
    assert!(harness.runtime().state().transient_preview_active);
    assert_eq!(snap.session_id.as_deref(), Some(session_id.as_str()));
    assert_eq!(snap.active_drag_kind.as_deref(), Some("pointer"));
    assert_eq!(snap.hit_window, Some(1));
    assert!(snap.hit_local.is_some());
    assert!(snap.modifiers.alt);

    // 6. Commit：释放指针并提交，结束会话。
    let committed = harness.gesture_commit().expect("commit gesture");
    assert_eq!(committed.action, "commit");
    assert!(!harness.gesture_manager().is_active());
    assert_eq!(harness.runtime().state().pointer_ups.len(), 1);
    assert!(!harness.runtime().state().drag_ends.is_empty());
    assert!(!harness.runtime().state().transient_preview_active);
}

#[test]
fn semantic_anchor_resolution_and_outside_window_routing() {
    let mut harness = new_harness();
    let target_rect = harness
        .runtime()
        .semantics()
        .get(TARGET_NODE)
        .expect("target node in semantics")
        .bounds;

    // 校验所有语义锚点落点均位于目标节点矩形内部。
    for anchor in [
        SemanticAnchor::Center,
        SemanticAnchor::LeftEdge,
        SemanticAnchor::RightEdge,
        SemanticAnchor::TopEdge,
        SemanticAnchor::BottomEdge,
        SemanticAnchor::TabBar,
        SemanticAnchor::Gutter,
    ] {
        let pt = resolve_anchor_point(target_rect, anchor, [0.0, 0.0]);
        assert!(
            target_rect.contains_point(pt),
            "anchor {:?} resolved outside bounds: {:?}",
            anchor,
            pt
        );
    }

    // 开启手势并拖拽至窗外相对落点，验证诊断快照中 hit_window 为 None。
    let _ = harness
        .gesture_begin(SemanticAnchorTarget::node(SOURCE_NODE))
        .expect("begin gesture");
    let outside = harness
        .gesture_move(SemanticAnchorTarget::outside_window(1, 64.0, 0.0), 4)
        .expect("move outside window");
    assert_eq!(outside.pointer, Vec2::new(864.0, 300.0));
    assert_eq!(outside.snapshot.hit_window, None);
    assert_eq!(outside.snapshot.hit_local, None);

    // 再切回显式调试原始窗口坐标。
    let raw = harness
        .gesture_move(SemanticAnchorTarget::raw_window_point(1, 120.0, 64.0), 2)
        .expect("move to raw window point");
    assert_eq!(raw.pointer, Vec2::new(120.0, 64.0));
    assert_eq!(raw.snapshot.hit_window, Some(1));
    assert_eq!(raw.snapshot.hit_local, Some([120.0, 64.0]));

    let _ = harness.gesture_commit().expect("commit");
}

#[test]
fn deterministic_virtual_clock_advances_without_sleep() {
    let mut harness = new_harness();
    assert_eq!(harness.clock().mode(), ClockMode::Virtual);

    let ticks_before = harness.runtime().state().tick_count;
    let dt_before = harness.runtime().state().accumulated_dt;
    let report = harness.advance_ms(500);

    assert_eq!(report.requested_ms, 500);
    assert_eq!(report.steps, 30);
    assert!((report.frame_dt_secs - VIRTUAL_FRAME_DT_SECS).abs() < 1e-6);
    assert_eq!(harness.clock().now_ms(), 500);
    assert_eq!(harness.runtime().state().tick_count - ticks_before, 30);
    assert!((harness.runtime().state().accumulated_dt - dt_before - 0.5).abs() < 1e-4);
}

#[test]
fn lease_timeout_automatically_rolls_back_and_blocks_stale_actions() {
    let mut harness = new_harness().with_gesture_lease_timeout_ms(1_000);

    let begin = harness
        .gesture_begin(SemanticAnchorTarget::node(SOURCE_NODE))
        .expect("begin gesture");
    let sid = begin.session_id.expect("session id");

    // 外部推进虚拟时钟超过 1s 租约上限。
    let _ = harness.advance_ms(1_200);

    // 继续尝试移动应触发租约超时自动回滚并返回 LeaseExpired。
    let err = harness
        .gesture_move(SemanticAnchorTarget::node(TARGET_NODE), 2)
        .expect_err("stale session should fail with LeaseExpired");
    match err {
        GestureSessionError::LeaseExpired {
            session_id,
            overdue_ms,
        } => {
            assert_eq!(session_id, sid);
            assert!(overdue_ms >= 200);
        }
        other => panic!("expected LeaseExpired, got {other:?}"),
    }

    assert!(!harness.gesture_manager().is_active());
    let term = harness
        .gesture_manager()
        .last_termination()
        .expect("termination recorded");
    assert_eq!(term.reason, GestureCancelReason::LeaseExpired);
    assert!(!harness.runtime().state().pointer_ups.is_empty());
    assert!(
        harness
            .runtime()
            .state()
            .keys
            .iter()
            .any(|(k, pressed, _)| *k == AppKey::Escape && *pressed)
    );
}

#[test]
fn reentrant_begin_safely_rolls_back_orphan_session_with_unique_id() {
    let mut harness = new_harness();

    let first = harness
        .gesture_begin(SemanticAnchorTarget::node(SOURCE_NODE))
        .expect("first begin");
    let first_id = first.session_id.expect("first session id");

    // 未关闭第一会话时直接开启第二会话：旧孤儿会话应被自动安全回滚。
    let second = harness
        .gesture_begin(SemanticAnchorTarget::node(TARGET_NODE))
        .expect("second begin");
    let second_id = second.session_id.expect("second session id");

    assert_ne!(first_id, second_id);
    let orphan = second
        .preempted_orphan
        .expect("orphan session rollback reported");
    assert_eq!(orphan.session_id, first_id);
    assert_eq!(orphan.reason, GestureCancelReason::OrphanReentry);
    assert_eq!(harness.runtime().state().pointer_ups.len(), 1);
    assert!(harness.gesture_manager().is_active());

    let _ = harness.gesture_commit().expect("commit second");
}

#[test]
fn physical_pointer_and_escape_preempt_active_gesture() {
    let mut harness = new_harness();

    // 1. 物理鼠标按下抢占取消。
    let first = harness
        .gesture_begin(SemanticAnchorTarget::node(SOURCE_NODE))
        .expect("begin first");
    let first_id = first.session_id.expect("first id");
    let term = harness
        .preempt_gesture_by_physical_pointer_down()
        .expect("physical pointer preempts active gesture");
    assert_eq!(term.session_id, first_id);
    assert_eq!(term.reason, GestureCancelReason::HumanPointerPreempt);
    assert!(!harness.gesture_manager().is_active());

    // 2. 非 Escape 物理键不抢占；物理 Escape 键立即抢占取消。
    let second = harness
        .gesture_begin(SemanticAnchorTarget::node(SOURCE_NODE))
        .expect("begin second");
    let second_id = second.session_id.expect("second id");
    assert!(
        harness
            .preempt_gesture_by_physical_key_down(AppKey::Tab)
            .is_none()
    );
    assert!(harness.gesture_manager().is_active());

    let esc_term = harness
        .preempt_gesture_by_physical_key_down(AppKey::Escape)
        .expect("physical Escape preempts active gesture");
    assert_eq!(esc_term.session_id, second_id);
    assert_eq!(esc_term.reason, GestureCancelReason::HumanEscapePreempt);
    assert!(!harness.gesture_manager().is_active());
}

#[test]
fn explicit_cancel_and_protocol_serde_roundtrip() {
    let mut harness = new_harness();
    let _ = harness
        .gesture(StagedGestureAction::Begin {
            target: SemanticAnchorTarget::node_with_offset(
                SOURCE_NODE,
                SemanticAnchor::TabBar,
                [4.0, 2.0],
            ),
            button: GesturePointerButton::Left,
        })
        .expect("begin via execute");

    let snap = harness.drag_snapshot();
    let snap_json = serde_json::to_string(&snap).expect("serialize DragDiagnosticsSnapshot");
    let snap_back: DragDiagnosticsSnapshot =
        serde_json::from_str(&snap_json).expect("deserialize DragDiagnosticsSnapshot");
    assert_eq!(snap, snap_back);

    let action = StagedGestureAction::Hover { ms: 500 };
    let action_json = serde_json::to_string(&action).expect("serialize StagedGestureAction");
    let action_back: StagedGestureAction =
        serde_json::from_str(&action_json).expect("deserialize StagedGestureAction");
    assert_eq!(action, action_back);

    let cancelled = harness
        .gesture(StagedGestureAction::Cancel)
        .expect("cancel active gesture");
    assert_eq!(cancelled.action, "cancel");
    assert!(!harness.gesture_manager().is_active());
    assert_eq!(
        harness
            .gesture_manager()
            .last_termination()
            .map(|t| t.reason),
        Some(GestureCancelReason::ExplicitCancel)
    );
}
