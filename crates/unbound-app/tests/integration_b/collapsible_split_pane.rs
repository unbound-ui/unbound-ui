//! L2 无头集成测试：验证可折叠分栏平滑过渡容器（入场/展开/折叠/中途反相/拖拽抢占/减弱动画）
//! 以及 `TreeView` 箭头旋转宿主帧步进的 ADR-0107 脏标与静息 0 唤醒不变量。

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use unbound_abi::RawNodeDesc;
use unbound_anim::{CollapsiblePaneAnimator, MotionPolicy};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    collapsible_split_first_key, collapsible_split_inner_key, collapsible_split_second_key,
    collapsible_split_spacer_key, preempt_collapsible_pane_on_pointer_down,
    step_collapsible_pane_dirty, step_tree_view_chevron_dirty,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{SplitPane, TreeViewDesc, TreeViewState};
use unbound_world::virtualize::TreeRow;

const SPLIT_KEY: u64 = 91_430;
const FIRST_SLOT_KEY: u64 = collapsible_split_first_key(SPLIT_KEY);
const INNER_PANE_KEY: u64 = collapsible_split_inner_key(SPLIT_KEY);
const SPACER_KEY: u64 = collapsible_split_spacer_key(SPLIT_KEY);
const SECOND_PANE_KEY: u64 = collapsible_split_second_key(SPLIT_KEY);
const FIRST_CHILD_KEY: u64 = 91_431;
const SECOND_CHILD_KEY: u64 = 91_432;

/// 模拟真实宿主帧循环：先派发 `AppEvent::Tick { dt }` 推进动效，再重建视图与布局。
fn step_frame<A: Application>(rt: &mut AppRuntime<A>, dt: f32) {
    let _ = rt.tick(dt);
    let _ = rt.frame(0.0);
}

struct CollapsibleSplitTestState {
    ratio: f32,
    animator: CollapsiblePaneAnimator,
    last_tick_dirty: DirtyFlags,
}

struct CollapsibleSplitTestApp {
    initial_ratio: f32,
    initial_progress: f32,
    shared_ratio: Arc<Mutex<f32>>,
    commit_log: Arc<Mutex<Vec<f32>>>,
    first_mounted: Arc<AtomicBool>,
    preempt_count: Arc<AtomicUsize>,
}

impl CollapsibleSplitTestApp {
    fn new(initial_ratio: f32, initial_progress: f32) -> Self {
        Self {
            initial_ratio,
            initial_progress,
            shared_ratio: Arc::new(Mutex::new(initial_ratio)),
            commit_log: Arc::new(Mutex::new(Vec::new())),
            first_mounted: Arc::new(AtomicBool::new(false)),
            preempt_count: Arc::new(AtomicUsize::new(0)),
        }
    }
}

impl Application for CollapsibleSplitTestApp {
    type State = CollapsibleSplitTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        CollapsibleSplitTestState {
            ratio: self.initial_ratio,
            animator: CollapsiblePaneAnimator::settled(self.initial_progress),
            last_tick_dirty: DirtyFlags::NONE,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        let synced = *self.shared_ratio.lock().expect("lock");
        if (state.ratio - synced).abs() > 1e-6 {
            state.ratio = synced;
        }

        let mut dirty = DirtyFlags::NONE;
        match event {
            AppEvent::Tick { dt } => {
                let tick_dirty =
                    step_collapsible_pane_dirty(&mut state.animator, dt, ctx.motion_policy());
                state.last_tick_dirty = tick_dirty;
                dirty = dirty.merge(tick_dirty);
            }
            ref other => {
                let preempt_dirty =
                    preempt_collapsible_pane_on_pointer_down(SPLIT_KEY, other, &mut state.animator);
                if preempt_dirty != DirtyFlags::NONE {
                    self.preempt_count.fetch_add(1, Ordering::Relaxed);
                    dirty = dirty.merge(preempt_dirty);
                }
            }
        }
        EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let external_ratio = *self.shared_ratio.lock().expect("lock");
        let ratio = if (external_ratio - state.ratio).abs() > 1e-6 {
            external_ratio
        } else {
            state.ratio
        };
        let shared_ratio = Arc::clone(&self.shared_ratio);
        let commit_log = Arc::clone(&self.commit_log);
        let first_mounted = Arc::clone(&self.first_mounted);
        first_mounted.store(false, Ordering::Relaxed);

        let split = SplitPane::horizontal()
            .with_ratio(ratio)
            .with_handle_size(6.0)
            .on_ratio_commit(move |r| {
                *shared_ratio.lock().expect("lock") = r;
                commit_log.lock().expect("lock").push(r);
            });

        ui.collapsible_split_pane_with(
            SPLIT_KEY,
            split,
            &state.animator,
            |first| {
                first_mounted.store(true, Ordering::Relaxed);
                first.container(
                    FIRST_CHILD_KEY,
                    RawNodeDesc::container().size(200.0, 40.0),
                    |_| {},
                );
            },
            |second| {
                second.container(
                    SECOND_CHILD_KEY,
                    RawNodeDesc::container().size(120.0, 40.0),
                    |_| {},
                );
            },
        );
    }
}

#[test]
fn collapsible_split_pane_appear_collapse_push_geometry_and_zero_jump_handoff() {
    let app = CollapsibleSplitTestApp::new(0.30, 0.0);
    let first_mounted = Arc::clone(&app.first_mounted);
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    // 1. 初始折叠静息态：第一个面板延迟未挂载，主内容区占满 1000px。
    assert!(!first_mounted.load(Ordering::Relaxed));
    let second_collapsed = rt.widget_rect(SECOND_PANE_KEY).expect("second pane");
    assert!((second_collapsed.width() - 1000.0).abs() < 1.0);

    // 2. 触发入场（Appear，220ms Decelerate）：前几帧外层槽位远小于 min_first(180px)，
    //    验证绕过 SplitPane 双重钳制、内层定宽锁定目标宽度、分隔条紧贴槽位边缘、主内容区 Push 推挤。
    let target_extent = (1000.0 - 6.0) * 0.30;
    rt.state_mut().animator.appear();
    rt.invalidate();
    step_frame(&mut rt, 0.02);

    assert!(first_mounted.load(Ordering::Relaxed));
    assert_eq!(
        rt.state().last_tick_dirty,
        DirtyFlags::PAINT | DirtyFlags::LAYOUT
    );
    let mid_progress = rt.state().animator.progress();
    assert!(mid_progress > 0.0 && mid_progress < 1.0);

    let slot_rect = rt.widget_rect(FIRST_SLOT_KEY).expect("outer clip slot");
    let inner_rect = rt.widget_rect(INNER_PANE_KEY).expect("inner fixed pane");
    let spacer_rect = rt.widget_rect(SPACER_KEY).expect("moving divider");
    let second_rect = rt.widget_rect(SECOND_PANE_KEY).expect("pushed second pane");

    assert!(
        slot_rect.width() < 180.0,
        "transition slot must bypass 180px min_first clamping, got {}",
        slot_rect.width()
    );
    assert!(
        (slot_rect.width() - target_extent * mid_progress).abs() < 1.0,
        "slot width {} should equal target_extent * progress ({})",
        slot_rect.width(),
        target_extent * mid_progress
    );
    assert!(
        (inner_rect.width() - target_extent).abs() < 1.0,
        "inner pane width {} must remain locked at target_extent ({target_extent})",
        inner_rect.width()
    );
    assert!(
        (spacer_rect.origin.x - slot_rect.max().x).abs() < 1.0,
        "divider must hug outer slot right edge"
    );
    assert!(
        (second_rect.origin.x - spacer_rect.max().x).abs() < 1.0,
        "second pane must push immediately after divider"
    );
    assert!(
        (second_rect.width() - (1000.0 - slot_rect.width() - 6.0)).abs() < 1.0,
        "second pane width must equal remaining push space"
    );

    // 3. 步进至精确收敛帧（220ms 走完）：切回静态 SplitPane 零像素跳变，且下一帧严格返回 DirtyFlags::NONE。
    step_frame(&mut rt, 0.25);
    assert!(!rt.state().animator.is_animating());
    assert!((rt.state().animator.progress() - 1.0).abs() < 1e-6);
    assert_eq!(
        rt.state().last_tick_dirty,
        DirtyFlags::PAINT | DirtyFlags::LAYOUT
    );

    let first_settled = rt.widget_rect(FIRST_SLOT_KEY).expect("settled first");
    let spacer_settled = rt.widget_rect(SPACER_KEY).expect("settled spacer");
    let second_settled = rt.widget_rect(SECOND_PANE_KEY).expect("settled second");
    assert!((first_settled.width() - target_extent).abs() < 0.5);
    assert!((spacer_settled.origin.x - target_extent).abs() < 0.5);
    assert!((second_settled.width() - (1000.0 - 6.0 - target_extent)).abs() < 0.5);

    // 收敛后下一帧：静息 0 唤醒。
    step_frame(&mut rt, 1.0 / 60.0);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::NONE);

    // 4. 触发折叠（Collapse，160ms FastOutSlowIn）：收敛至 0.0 后延迟卸载第一个面板并归零唤醒。
    rt.state_mut().animator.collapse();
    rt.invalidate();
    step_frame(&mut rt, 0.08);
    assert!(rt.state().animator.is_animating());
    assert!(first_mounted.load(Ordering::Relaxed));

    step_frame(&mut rt, 0.12);
    assert!(!rt.state().animator.is_animating());
    assert!((rt.state().animator.progress() - 0.0).abs() < 1e-6);
    assert_eq!(
        rt.state().last_tick_dirty,
        DirtyFlags::PAINT | DirtyFlags::LAYOUT
    );
    assert!(
        !first_mounted.load(Ordering::Relaxed),
        "first pane must be unmounted once collapsed to 0.0"
    );
    let second_after_collapse = rt.widget_rect(SECOND_PANE_KEY).expect("second full");
    assert!((second_after_collapse.width() - 1000.0).abs() < 1.0);

    step_frame(&mut rt, 1.0 / 60.0);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::NONE);
}

#[test]
fn collapsible_split_pane_mid_flight_reversal_preserves_progress_and_scales_duration() {
    let app = CollapsibleSplitTestApp::new(0.30, 0.0);
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    rt.state_mut().animator.expand();
    rt.invalidate();
    step_frame(&mut rt, 0.09);
    let mid = rt.state().animator.progress();
    assert!(
        mid > 0.1 && mid < 0.9,
        "mid progress should be in (0.1, 0.9), got {mid}"
    );

    // 中途反相折叠：起始进度不跳变，且剩余时长按 `0.16 * mid` 等比缩放。
    rt.state_mut().animator.collapse();
    let reversed_start = rt.state().animator.progress();
    assert!((reversed_start - mid).abs() < 1e-5);
    let expected_duration = 0.16 * mid;
    assert!((rt.state().animator.duration_secs() - expected_duration).abs() < 1e-4);

    rt.invalidate();
    step_frame(&mut rt, expected_duration + 0.01);
    assert!(!rt.state().animator.is_animating());
    assert!((rt.state().animator.progress() - 0.0).abs() < 1e-6);

    step_frame(&mut rt, 1.0 / 60.0);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::NONE);
}

#[test]
fn collapsible_split_pane_divider_drag_preempts_animation_and_hands_off_seamlessly() {
    let app = CollapsibleSplitTestApp::new(0.30, 0.0);
    let commit_log = Arc::clone(&app.commit_log);
    let preempt_count = Arc::clone(&app.preempt_count);
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    // 启动展开动画并步进到中途位置。
    rt.state_mut().animator.expand();
    rt.invalidate();
    step_frame(&mut rt, 0.05);
    assert!(rt.state().animator.is_animating());
    let moving_spacer = rt.widget_rect(SPACER_KEY).expect("moving spacer");
    let start = moving_spacer.center();

    // 真实指针坐标流按下移动中的分隔条 -> 立即吸附至 1.0 -> 拖拽至 x=650 -> 松手提交新比例。
    rt.pointer_move(start);
    rt.pointer_down(start, PointerButton::Left);
    assert!(
        !rt.state().animator.is_animating(),
        "pressing divider during transition must snap animator immediately"
    );
    assert!((rt.state().animator.progress() - 1.0).abs() < 1e-6);
    assert!(preempt_count.load(Ordering::Relaxed) >= 1);

    rt.pointer_move(Vec2::new(start.x + 25.0, start.y));
    rt.pointer_move(Vec2::new(650.0, start.y));
    step_frame(&mut rt, 1.0 / 60.0);

    rt.pointer_up(Vec2::new(650.0, start.y), PointerButton::Left);
    step_frame(&mut rt, 1.0 / 60.0);

    let commits = commit_log.lock().expect("lock");
    assert_eq!(
        commits.len(),
        1,
        "release after preempted drag should commit once"
    );
    assert!(
        (commits[0] - 647.0 / 994.0).abs() < 0.015,
        "committed ratio should track dragged pointer near 0.65, got {}",
        commits[0]
    );
}

#[test]
fn collapsible_split_pane_reduced_motion_snaps_immediately_with_zero_idle_wakeups() {
    let app = CollapsibleSplitTestApp::new(0.30, 0.0);
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.set_motion_policy(MotionPolicy::reduced());
    rt.frame(0.0);

    rt.state_mut().animator.appear();
    rt.invalidate();
    step_frame(&mut rt, 0.0);

    assert!(!rt.state().animator.is_animating());
    assert!((rt.state().animator.progress() - 1.0).abs() < 1e-6);
    assert_eq!(
        rt.state().last_tick_dirty,
        DirtyFlags::PAINT | DirtyFlags::LAYOUT
    );

    step_frame(&mut rt, 1.0 / 60.0);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::NONE);
}

fn demo_tree_roots() -> Vec<TreeRow> {
    vec![TreeRow::new(1, 0, true), TreeRow::new(4, 0, false)]
}

fn demo_tree_children(id: u64) -> Vec<TreeRow> {
    match id {
        1 => vec![TreeRow::new(2, 1, false), TreeRow::new(3, 1, false)],
        _ => Vec::new(),
    }
}

struct TreeChevronAppState {
    tree: std::cell::RefCell<TreeViewState>,
    last_tick_dirty: DirtyFlags,
}

struct TreeChevronApp;

impl Application for TreeChevronApp {
    type State = TreeChevronAppState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        let mut tree = TreeViewState::new(28.0);
        let roots = demo_tree_roots();
        tree.rebuild(&roots, demo_tree_children);
        tree.set_row_label(1, "Workspace");
        tree.set_row_label(2, "src");
        tree.set_row_label(3, "tests");
        tree.set_row_label(4, "README.md");
        TreeChevronAppState {
            tree: std::cell::RefCell::new(tree),
            last_tick_dirty: DirtyFlags::NONE,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Tick { dt } = event {
            let dirty = step_tree_view_chevron_dirty(state.tree.get_mut(), dt, ctx.motion_policy());
            state.last_tick_dirty = dirty;
            return EventOutcome::new(dirty);
        }
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let mut tree = state.tree.borrow_mut();
        ui.tree_view(
            91_500,
            TreeViewDesc::new(Rect::new(0.0, 0.0, 300.0, 400.0)),
            &mut tree,
        );
    }
}

#[test]
fn tree_view_chevron_frame_tick_marks_paint_only_and_zero_wakeups_after_settle() {
    let mut rt = AppRuntime::new(TreeChevronApp, Vec2::new(400.0, 400.0));
    rt.frame(0.0);

    // 静息态无活跃箭头动画，返回 DirtyFlags::NONE。
    step_frame(&mut rt, 1.0 / 60.0);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::NONE);
    assert_eq!(rt.state().tree.borrow().active_chevron_animation_count(), 0);

    // 展开节点 1：活跃期仅标 DirtyFlags::PAINT（不含 LAYOUT）。
    let roots = demo_tree_roots();
    assert!(
        rt.state_mut()
            .tree
            .get_mut()
            .toggle_expanded(1, &roots, demo_tree_children)
    );
    assert_eq!(rt.state().tree.borrow().active_chevron_animation_count(), 1);
    step_frame(&mut rt, 0.06);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::PAINT);
    assert!(!rt.state().last_tick_dirty.contains(DirtyFlags::LAYOUT));
    let mid_angle = rt.state().tree.borrow().chevron_angle_deg(1);
    assert!(mid_angle > 0.0 && mid_angle < 90.0);

    // 收敛帧返回最后一次 DirtyFlags::PAINT 并清空活跃表，下一帧严格 DirtyFlags::NONE。
    step_frame(&mut rt, 0.20);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::PAINT);
    assert_eq!(rt.state().tree.borrow().active_chevron_animation_count(), 0);
    assert!((rt.state().tree.borrow().chevron_angle_deg(1) - 90.0).abs() < 1e-4);

    step_frame(&mut rt, 1.0 / 60.0);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::NONE);

    // 减弱动画模式：收起节点 1 在 0ms 瞬切回 0° 且下一帧严格 DirtyFlags::NONE。
    rt.set_motion_policy(MotionPolicy::reduced());
    assert!(
        rt.state_mut()
            .tree
            .get_mut()
            .toggle_expanded(1, &roots, demo_tree_children)
    );
    step_frame(&mut rt, 0.0);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::PAINT);
    assert_eq!(rt.state().tree.borrow().active_chevron_animation_count(), 0);
    assert!((rt.state().tree.borrow().chevron_angle_deg(1) - 0.0).abs() < 1e-4);

    step_frame(&mut rt, 1.0 / 60.0);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::NONE);
}
