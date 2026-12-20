//! L2 无头集成测试：验证声明式对称可折叠分栏/侧栏运行时托管架构（ADR-0129 / #1829）：
//! - `SplitSide::First` 与 `SplitSide::Second`（水平/垂直）对称推挤与零像素跳变交还；
//! - `collapsed_extent > 0.0` 紧凑图标条平滑插值与常驻挂载；
//! - 运行时内聚分隔条拖拽抢占（零应用层 `reduce` 胶水）；
//! - `ScopedFreeze` 后台切页自动吸附终态与 ADR-0107 收敛后零唤醒；
//! - `ViewBuilder::is_pane_transitioning(key)` 与单次 `on_settled` 回调；
//! - `ViewBuilder::collapsible_side_pane`（`Push | Overlay`）；
//! - 以及 `TreeView` 箭头旋转宿主帧步进的 ADR-0107 脏标不变量。

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use unbound_abi::RawNodeDesc;
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, CollapsiblePaneMode, CollapsiblePaneOptions,
    DirtyFlags, EventOutcome, ViewBuilder, collapsible_side_pane_inner_key,
    collapsible_side_pane_slot_key, collapsible_split_first_key, collapsible_split_inner_key,
    collapsible_split_second_key, collapsible_split_spacer_key, step_tree_view_animations_dirty,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{DrawerSide, SplitPane, SplitSide, TreeViewDesc, TreeViewState};
use unbound_world::virtualize::TreeRow;

const SPLIT_KEY: u64 = 91_430;
const FIRST_SLOT_KEY: u64 = collapsible_split_first_key(SPLIT_KEY);
const INNER_PANE_KEY: u64 = collapsible_split_inner_key(SPLIT_KEY);
const SPACER_KEY: u64 = collapsible_split_spacer_key(SPLIT_KEY);
const SECOND_PANE_KEY: u64 = collapsible_split_second_key(SPLIT_KEY);
const FIRST_CHILD_KEY: u64 = 91_431;
const SECOND_CHILD_KEY: u64 = 91_432;

const SIDE_PANE_KEY: u64 = 91_450;
const SIDE_SLOT_KEY: u64 = collapsible_side_pane_slot_key(SIDE_PANE_KEY);
const SIDE_INNER_KEY: u64 = collapsible_side_pane_inner_key(SIDE_PANE_KEY);
const SIDE_MAIN_KEY: u64 = 91_451;

/// 模拟真实宿主帧循环：先派发 `tick(dt)` 由运行时自动步进，再重建视图与布局。
fn step_frame<A: Application>(rt: &mut AppRuntime<A>, dt: f32) -> DirtyFlags {
    let dirty = rt.tick(dt);
    let _ = rt.frame(0.0);
    dirty
}

struct DeclarativeSplitState {
    ratio: f32,
    open: bool,
    side: SplitSide,
    horizontal: bool,
    appear_on_mount: bool,
    collapsed_extent: f32,
}

struct DeclarativeSplitApp {
    initial: DeclarativeSplitState,
    shared_ratio: Arc<Mutex<f32>>,
    commit_log: Arc<Mutex<Vec<f32>>>,
    first_mounted: Arc<AtomicBool>,
    second_mounted: Arc<AtomicBool>,
    settled_log: Arc<Mutex<Vec<bool>>>,
    last_view_transitioning: Arc<AtomicBool>,
    on_handle_double_click: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl DeclarativeSplitApp {
    fn new(side: SplitSide, horizontal: bool, ratio: f32, open: bool) -> Self {
        Self {
            initial: DeclarativeSplitState {
                ratio,
                open,
                side,
                horizontal,
                appear_on_mount: false,
                collapsed_extent: 0.0,
            },
            shared_ratio: Arc::new(Mutex::new(ratio)),
            commit_log: Arc::new(Mutex::new(Vec::new())),
            first_mounted: Arc::new(AtomicBool::new(false)),
            second_mounted: Arc::new(AtomicBool::new(false)),
            settled_log: Arc::new(Mutex::new(Vec::new())),
            last_view_transitioning: Arc::new(AtomicBool::new(false)),
            on_handle_double_click: None,
        }
    }

    fn with_handle_double_click(mut self, cb: impl Fn() + Send + Sync + 'static) -> Self {
        self.on_handle_double_click = Some(Arc::new(cb));
        self
    }

    fn with_appear_on_mount(mut self, appear: bool) -> Self {
        self.initial.appear_on_mount = appear;
        self
    }

    fn with_collapsed_extent(mut self, extent: f32) -> Self {
        self.initial.collapsed_extent = extent;
        self
    }
}

impl Application for DeclarativeSplitApp {
    type State = DeclarativeSplitState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DeclarativeSplitState {
            ratio: self.initial.ratio,
            open: self.initial.open,
            side: self.initial.side,
            horizontal: self.initial.horizontal,
            appear_on_mount: self.initial.appear_on_mount,
            collapsed_extent: self.initial.collapsed_extent,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        // 零手工动画器步进或拖拽抢占胶水：全部由 AppRuntime 自动托管。
        let synced = *self.shared_ratio.lock().expect("lock");
        if (state.ratio - synced).abs() > 1e-6 {
            state.ratio = synced;
        }
        EventOutcome::default()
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
        let second_mounted = Arc::clone(&self.second_mounted);
        let settled_log = Arc::clone(&self.settled_log);
        first_mounted.store(false, Ordering::Relaxed);
        second_mounted.store(false, Ordering::Relaxed);

        let mut split = if state.horizontal {
            SplitPane::horizontal()
        } else {
            SplitPane::vertical()
        }
        .with_ratio(ratio)
        .with_handle_size(6.0)
        .on_ratio_commit(move |r| {
            *shared_ratio.lock().expect("lock") = r;
            commit_log.lock().expect("lock").push(r);
        });
        if let Some(cb) = &self.on_handle_double_click {
            let cb = Arc::clone(cb);
            split = split.on_handle_double_click(move || cb());
        }

        let options = CollapsiblePaneOptions::new()
            .with_appear_on_mount(state.appear_on_mount)
            .with_collapsed_extent(state.collapsed_extent)
            .with_on_settled(move |open| {
                settled_log.lock().expect("lock").push(open);
            });

        ui.collapsible_split_pane(
            SPLIT_KEY,
            split,
            state.side,
            state.open,
            options,
            |first| {
                first_mounted.store(true, Ordering::Relaxed);
                first.container(
                    FIRST_CHILD_KEY,
                    RawNodeDesc::container().size(200.0, 40.0),
                    |_| {},
                );
            },
            |second| {
                second_mounted.store(true, Ordering::Relaxed);
                second.container(
                    SECOND_CHILD_KEY,
                    RawNodeDesc::container().size(120.0, 40.0),
                    |_| {},
                );
            },
        );
        self.last_view_transitioning
            .store(ui.is_pane_transitioning(SPLIT_KEY), Ordering::Relaxed);
    }
}

#[test]
fn collapsible_split_pane_first_side_declarative_lifecycle_and_zero_idle_wakeups() {
    let app =
        DeclarativeSplitApp::new(SplitSide::First, true, 0.30, true).with_appear_on_mount(true);
    let first_mounted = Arc::clone(&app.first_mounted);
    let settled_log = Arc::clone(&app.settled_log);
    let view_transitioning = Arc::clone(&app.last_view_transitioning);

    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    // 1. 首次挂载 appear_on_mount = true 自动启动 220ms Appear 过渡。
    assert!(rt.is_pane_transitioning(SPLIT_KEY));
    assert!(view_transitioning.load(Ordering::Relaxed));
    assert!(rt.has_active_animations());
    assert!(first_mounted.load(Ordering::Relaxed));

    // 2. 步进 20ms：中间帧保持 Tier1ZeroLayout（仅 DirtyFlags::PAINT，无 LAYOUT 重排），
    //    外层裁切槽位绕过 min_first 钳制，内层定宽锁定 target_extent，主内容区 Push 推挤。
    let target_extent = (1000.0 - 6.0) * 0.30;
    let mid_dirty = step_frame(&mut rt, 0.02);
    assert!(mid_dirty.contains(DirtyFlags::PAINT));
    assert!(!mid_dirty.contains(DirtyFlags::LAYOUT));
    let mid_progress = rt.collapsible_pane_progress(SPLIT_KEY).expect("progress");
    assert!(mid_progress > 0.0 && mid_progress < 1.0);

    let slot_rect = rt.widget_rect(FIRST_SLOT_KEY).expect("outer clip slot");
    let inner_rect = rt.widget_rect(INNER_PANE_KEY).expect("inner fixed pane");
    let spacer_rect = rt.widget_rect(SPACER_KEY).expect("moving divider");
    let second_rect = rt.widget_rect(SECOND_PANE_KEY).expect("pushed second pane");

    assert!(slot_rect.width() < 180.0);
    assert!((slot_rect.width() - target_extent * mid_progress).abs() < 1.0);
    assert!((inner_rect.width() - target_extent).abs() < 1.0);
    assert!((spacer_rect.origin.x - slot_rect.max().x).abs() < 1.0);
    assert!((second_rect.origin.x - spacer_rect.max().x).abs() < 1.0);
    assert!((second_rect.width() - (1000.0 - slot_rect.width() - 6.0)).abs() < 1.0);

    // 3. 步进至精确收敛帧：补 1 次 LAYOUT 对齐交还静态 SplitPane 零像素跳变，触发一次 on_settled(true)。
    let settle_dirty = step_frame(&mut rt, 0.25);
    assert!(settle_dirty.contains(DirtyFlags::LAYOUT | DirtyFlags::PAINT));
    assert!(!rt.is_pane_transitioning(SPLIT_KEY));
    assert!(!view_transitioning.load(Ordering::Relaxed));
    assert_eq!(*settled_log.lock().expect("lock"), vec![true]);

    let first_settled = rt.widget_rect(FIRST_SLOT_KEY).expect("settled first");
    let spacer_settled = rt.widget_rect(SPACER_KEY).expect("settled spacer");
    let second_settled = rt.widget_rect(SECOND_PANE_KEY).expect("settled second");
    assert!((first_settled.width() - target_extent).abs() < 0.5);
    assert!((spacer_settled.origin.x - target_extent).abs() < 0.5);
    assert!((second_settled.width() - (1000.0 - 6.0 - target_extent)).abs() < 0.5);

    // 4. 收敛后下一帧：ADR-0107 严格 DirtyFlags::NONE 且无活跃动画。
    let idle_dirty = step_frame(&mut rt, 1.0 / 60.0);
    assert_eq!(idle_dirty, DirtyFlags::NONE);
    assert!(!rt.has_active_animations());

    // 5. 声明态翻转 open = false -> 当帧立即卸载真实子树 first 并经只读 Ghost 退场，收敛后停表。
    rt.state_mut().open = false;
    rt.invalidate();
    rt.frame(0.0);
    assert!(rt.is_pane_transitioning(SPLIT_KEY));
    assert!(!first_mounted.load(Ordering::Relaxed));
    let exit_mid_dirty = step_frame(&mut rt, 0.08);
    assert!(exit_mid_dirty.contains(DirtyFlags::PAINT));
    assert!(!exit_mid_dirty.contains(DirtyFlags::LAYOUT));
    assert!(!first_mounted.load(Ordering::Relaxed));

    let _ = step_frame(&mut rt, 0.20);
    assert!(!rt.is_pane_transitioning(SPLIT_KEY));
    assert!(!first_mounted.load(Ordering::Relaxed));
    assert_eq!(*settled_log.lock().expect("lock"), vec![true, false]);
    let second_full = rt.widget_rect(SECOND_PANE_KEY).expect("second full");
    assert!((second_full.width() - 1000.0).abs() < 1.0);

    let post_collapse_idle = step_frame(&mut rt, 1.0 / 60.0);
    assert_eq!(post_collapse_idle, DirtyFlags::NONE);
}

#[test]
fn collapsible_split_pane_second_side_horizontal_and_vertical_symmetry() {
    // 1. 水平右侧（SplitSide::Second）从折叠展开到静息，验证零回流裁切展开与零跳变交还。
    let app = DeclarativeSplitApp::new(SplitSide::Second, true, 0.70, false);
    let second_mounted = Arc::clone(&app.second_mounted);
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    assert!(!second_mounted.load(Ordering::Relaxed));
    let first_full = rt.widget_rect(FIRST_SLOT_KEY).expect("first full");
    assert!((first_full.width() - 1000.0).abs() < 1.0);

    let target_second = (1000.0 - 6.0) * 0.30;
    rt.state_mut().open = true;
    rt.invalidate();
    rt.frame(0.0);
    assert!(rt.is_pane_transitioning(SPLIT_KEY));

    let _ = step_frame(&mut rt, 0.06);
    assert!(second_mounted.load(Ordering::Relaxed));
    let progress = rt.collapsible_pane_progress(SPLIT_KEY).expect("progress");
    assert!(progress > 0.0 && progress < 1.0);

    let first_rect = rt.widget_rect(FIRST_SLOT_KEY).expect("main first");
    let spacer_rect = rt.widget_rect(SPACER_KEY).expect("divider");
    let second_slot = rt.widget_rect(SECOND_PANE_KEY).expect("second clip slot");
    let inner_rect = rt.widget_rect(INNER_PANE_KEY).expect("inner fixed second");

    assert!((second_slot.width() - target_second * progress).abs() < 1.0);
    assert!((inner_rect.width() - target_second).abs() < 1.0);
    // 右侧内层紧贴分隔条右缘（inner_axial_offset == 0.0），左缘与 second_slot 完全对齐。
    assert!((inner_rect.origin.x - second_slot.origin.x).abs() < 1.0);
    assert!((spacer_rect.max().x - second_slot.origin.x).abs() < 1.0);
    assert!((first_rect.max().x - spacer_rect.origin.x).abs() < 1.0);

    // 收敛至展开静息态：与静态 SplitPane 1:1 零跳变。
    let _ = step_frame(&mut rt, 0.25);
    assert!(!rt.is_pane_transitioning(SPLIT_KEY));
    let first_settled = rt.widget_rect(FIRST_SLOT_KEY).expect("settled first");
    let second_settled = rt.widget_rect(SECOND_PANE_KEY).expect("settled second");
    assert!((first_settled.width() - (1000.0 - 6.0) * 0.70).abs() < 0.5);
    assert!((second_settled.width() - target_second).abs() < 0.5);
    assert_eq!(step_frame(&mut rt, 1.0 / 60.0), DirtyFlags::NONE);

    // 2. 垂直下侧（SplitSide::Second, horizontal = false）对称验证。
    let v_app = DeclarativeSplitApp::new(SplitSide::Second, false, 0.75, false);
    let mut v_rt = AppRuntime::new(v_app, Vec2::new(800.0, 600.0));
    v_rt.frame(0.0);
    v_rt.state_mut().open = true;
    v_rt.invalidate();
    v_rt.frame(0.0);
    let _ = step_frame(&mut v_rt, 0.06);
    let v_second_slot = v_rt.widget_rect(SECOND_PANE_KEY).expect("v second slot");
    let v_inner = v_rt.widget_rect(INNER_PANE_KEY).expect("v inner");
    let v_spacer = v_rt.widget_rect(SPACER_KEY).expect("v spacer");
    assert!((v_inner.origin.y - v_second_slot.origin.y).abs() < 1.0);
    assert!((v_spacer.max().y - v_second_slot.origin.y).abs() < 1.0);
    let _ = step_frame(&mut v_rt, 0.25);
    assert_eq!(step_frame(&mut v_rt, 1.0 / 60.0), DirtyFlags::NONE);
}

#[test]
fn collapsible_split_pane_compact_collapsed_extent_interpolates_without_unmounting() {
    let app =
        DeclarativeSplitApp::new(SplitSide::First, true, 0.30, false).with_collapsed_extent(48.0);
    let first_mounted = Arc::clone(&app.first_mounted);
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    // 初始紧凑折叠态：仍挂载内容且宽度精确锁定 48.0px。
    assert!(first_mounted.load(Ordering::Relaxed));
    assert!(!rt.is_pane_transitioning(SPLIT_KEY));
    let compact_slot = rt.widget_rect(FIRST_SLOT_KEY).expect("compact slot");
    assert!((compact_slot.width() - 48.0).abs() < 1.0);

    // 展开过渡中途：宽度位于 (48.0, target_extent) 之间。
    rt.state_mut().open = true;
    rt.invalidate();
    rt.frame(0.0);
    let _ = step_frame(&mut rt, 0.08);
    let mid_slot = rt.widget_rect(FIRST_SLOT_KEY).expect("mid slot");
    assert!(mid_slot.width() > 48.0 && mid_slot.width() < (1000.0 - 6.0) * 0.30);

    // 折叠回紧凑态后依然保持挂载且宽度回到 48.0px。
    let _ = step_frame(&mut rt, 0.20);
    rt.state_mut().open = false;
    rt.invalidate();
    rt.frame(0.0);
    let _ = step_frame(&mut rt, 0.25);
    assert!(first_mounted.load(Ordering::Relaxed));
    let settled_compact = rt.widget_rect(FIRST_SLOT_KEY).expect("settled compact");
    assert!((settled_compact.width() - 48.0).abs() < 1.0);
    assert_eq!(step_frame(&mut rt, 1.0 / 60.0), DirtyFlags::NONE);
}

#[test]
fn collapsible_split_pane_runtime_divider_drag_preempts_without_app_glue() {
    let app = DeclarativeSplitApp::new(SplitSide::First, true, 0.30, false);
    let commit_log = Arc::clone(&app.commit_log);
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    // 启动展开过渡并步进至中途。
    rt.state_mut().open = true;
    rt.invalidate();
    rt.frame(0.0);
    let _ = step_frame(&mut rt, 0.05);
    assert!(rt.is_pane_transitioning(SPLIT_KEY));

    let moving_spacer = rt.widget_rect(SPACER_KEY).expect("moving spacer");
    let start = moving_spacer.center();

    // 真实指针流按下分隔条 -> 运行时内聚抢占吸附至 1.0 -> 拖拽至 x=650 -> 松手提交。
    rt.pointer_move(start);
    rt.pointer_down(start, PointerButton::Left);
    assert!(
        !rt.is_pane_transitioning(SPLIT_KEY),
        "runtime must preempt collapsible pane transition on divider press"
    );
    assert!((rt.collapsible_pane_progress(SPLIT_KEY).unwrap() - 1.0).abs() < 1e-6);

    rt.pointer_move(Vec2::new(start.x + 25.0, start.y));
    rt.pointer_move(Vec2::new(650.0, start.y));
    let _ = step_frame(&mut rt, 1.0 / 60.0);

    rt.pointer_up(Vec2::new(650.0, start.y), PointerButton::Left);
    let _ = step_frame(&mut rt, 1.0 / 60.0);

    let commits = commit_log.lock().expect("lock");
    assert_eq!(commits.len(), 1);
    assert!(
        (commits[0] - 647.0 / 994.0).abs() < 0.02,
        "committed ratio should track dragged pointer near 0.65, got {}",
        commits[0]
    );
}

#[test]
fn collapsible_split_pane_scoped_freeze_snaps_background_tab_and_stops_idle_wakeups() {
    const TAB_SCOPE_ID: u64 = 0x7AB0_1829;
    let app = DeclarativeSplitApp::new(SplitSide::First, true, 0.30, false);
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    // 登记面板键到标签页作用域，启动展开过渡并步进至中途。
    rt.context()
        .state_store_mut()
        .register_scope_key(TAB_SCOPE_ID, SPLIT_KEY);
    rt.state_mut().open = true;
    rt.invalidate();
    rt.frame(0.0);
    let _ = step_frame(&mut rt, 0.04);
    assert!(rt.is_pane_transitioning(SPLIT_KEY));

    // 模拟切至后台标签页：冻结该作用域 -> 立即吸附至终态 1.0，次帧零唤醒。
    let frozen = rt.context().state_store_mut().freeze_scope(TAB_SCOPE_ID);
    assert!(frozen >= 1);
    assert!(!rt.is_pane_transitioning(SPLIT_KEY));
    assert!((rt.collapsible_pane_progress(SPLIT_KEY).unwrap() - 1.0).abs() < 1e-6);

    let idle_dirty = step_frame(&mut rt, 1.0 / 60.0);
    assert_eq!(idle_dirty, DirtyFlags::NONE);
    assert!(!rt.has_active_animations());
}

#[test]
fn collapsible_split_pane_reduced_motion_and_movement_disabled_snap_immediately() {
    let app = DeclarativeSplitApp::new(SplitSide::Second, true, 0.70, false);
    let settled_log = Arc::clone(&app.settled_log);
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.set_motion_policy(MotionPolicy::reduced());
    rt.frame(0.0);

    rt.state_mut().open = true;
    rt.invalidate();
    rt.frame(0.0);

    assert!(!rt.is_pane_transitioning(SPLIT_KEY));
    assert!((rt.collapsible_pane_progress(SPLIT_KEY).unwrap() - 1.0).abs() < 1e-6);
    assert_eq!(*settled_log.lock().expect("lock"), vec![true]);
    assert_eq!(step_frame(&mut rt, 1.0 / 60.0), DirtyFlags::NONE);

    // 仅关闭 Movement 分类同样 0ms 瞬切。
    let no_movement = MotionPolicy::normal().with_category(
        MotionCategory::Movement,
        unbound_anim::CategoryMotionPolicy::new(false, 1.0),
    );
    rt.set_motion_policy(no_movement);
    rt.state_mut().open = false;
    rt.invalidate();
    rt.frame(0.0);
    assert!(!rt.is_pane_transitioning(SPLIT_KEY));
    assert!((rt.collapsible_pane_progress(SPLIT_KEY).unwrap() - 0.0).abs() < 1e-6);
    assert_eq!(step_frame(&mut rt, 1.0 / 60.0), DirtyFlags::NONE);
}

struct SidePaneTestState {
    open: bool,
    side: DrawerSide,
    mode: CollapsiblePaneMode,
    collapsed_extent: f32,
}

struct SidePaneTestApp {
    initial: SidePaneTestState,
    content_mounted: Arc<AtomicBool>,
}

impl Application for SidePaneTestApp {
    type State = SidePaneTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        SidePaneTestState {
            open: self.initial.open,
            side: self.initial.side,
            mode: self.initial.mode,
            collapsed_extent: self.initial.collapsed_extent,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let mounted = Arc::clone(&self.content_mounted);
        mounted.store(false, Ordering::Relaxed);
        let opts = CollapsiblePaneOptions::new().with_collapsed_extent(state.collapsed_extent);

        let root_desc = RawNodeDesc::container()
            .row()
            .width(unbound_abi::Dim::percent(100.0))
            .height(unbound_abi::Dim::percent(100.0));
        ui.container(91_449, root_desc, |row| {
            let mut main_desc = RawNodeDesc::container();
            main_desc.flex_grow = 1.0;
            main_desc.height = unbound_abi::Dim::percent(100.0);
            match state.mode {
                CollapsiblePaneMode::Push => {
                    row.collapsible_side_pane(
                        SIDE_PANE_KEY,
                        state.side,
                        state.open,
                        240.0,
                        CollapsiblePaneMode::Push,
                        opts,
                        |pane| {
                            mounted.store(true, Ordering::Relaxed);
                            pane.container(
                                91_452,
                                RawNodeDesc::container().size(240.0, 40.0),
                                |_| {},
                            );
                        },
                    );
                    row.container(SIDE_MAIN_KEY, main_desc, |_| {});
                }
                CollapsiblePaneMode::Overlay => {
                    row.container(SIDE_MAIN_KEY, main_desc, |_| {});
                    row.collapsible_side_pane(
                        SIDE_PANE_KEY,
                        state.side,
                        state.open,
                        240.0,
                        CollapsiblePaneMode::Overlay,
                        opts,
                        |pane| {
                            mounted.store(true, Ordering::Relaxed);
                            pane.container(
                                91_452,
                                RawNodeDesc::container().size(240.0, 40.0),
                                |_| {},
                            );
                        },
                    );
                }
            }
        });
    }
}

#[test]
fn collapsible_side_pane_supports_push_and_overlay_modes_with_auto_step() {
    // 1. Push 模式 + collapsed_extent = 48.0（工作区垂直标签栏形态）
    let push_app = SidePaneTestApp {
        initial: SidePaneTestState {
            open: false,
            side: DrawerSide::Left,
            mode: CollapsiblePaneMode::Push,
            collapsed_extent: 48.0,
        },
        content_mounted: Arc::new(AtomicBool::new(false)),
    };
    let mut push_rt = AppRuntime::new(push_app, Vec2::new(1000.0, 600.0));
    push_rt.frame(0.0);
    let main_collapsed = push_rt.widget_rect(SIDE_MAIN_KEY).expect("main");
    assert!((main_collapsed.width() - (1000.0 - 48.0)).abs() < 1.0);

    push_rt.state_mut().open = true;
    push_rt.invalidate();
    push_rt.frame(0.0);
    assert!(push_rt.is_pane_transitioning(SIDE_PANE_KEY));
    let _ = step_frame(&mut push_rt, 0.25);
    assert!(!push_rt.is_pane_transitioning(SIDE_PANE_KEY));
    let main_expanded = push_rt.widget_rect(SIDE_MAIN_KEY).expect("main expanded");
    assert!((main_expanded.width() - (1000.0 - 240.0)).abs() < 1.0);
    assert_eq!(step_frame(&mut push_rt, 1.0 / 60.0), DirtyFlags::NONE);

    // 2. Overlay 模式右侧贴边覆盖：不推挤主内容区，贴紧右缘展开。
    let overlay_mounted = Arc::new(AtomicBool::new(false));
    let overlay_app = SidePaneTestApp {
        initial: SidePaneTestState {
            open: false,
            side: DrawerSide::Right,
            mode: CollapsiblePaneMode::Overlay,
            collapsed_extent: 0.0,
        },
        content_mounted: Arc::clone(&overlay_mounted),
    };
    let mut overlay_rt = AppRuntime::new(overlay_app, Vec2::new(1000.0, 600.0));
    overlay_rt.frame(0.0);
    assert!(!overlay_mounted.load(Ordering::Relaxed));
    assert!((overlay_rt.widget_rect(SIDE_MAIN_KEY).unwrap().width() - 1000.0).abs() < 1.0);

    overlay_rt.state_mut().open = true;
    overlay_rt.invalidate();
    overlay_rt.frame(0.0);
    let _ = step_frame(&mut overlay_rt, 0.08);
    assert!(overlay_mounted.load(Ordering::Relaxed));
    let slot = overlay_rt.widget_rect(SIDE_SLOT_KEY).expect("overlay slot");
    let inner = overlay_rt
        .widget_rect(SIDE_INNER_KEY)
        .expect("overlay inner");
    assert!(
        (slot.max().x - 1000.0).abs() < 1.0,
        "right overlay must hug right edge"
    );
    assert!((inner.width() - 240.0).abs() < 1.0);
    assert!((overlay_rt.widget_rect(SIDE_MAIN_KEY).unwrap().width() - 1000.0).abs() < 1.0);

    let _ = step_frame(&mut overlay_rt, 0.20);
    assert!(!overlay_rt.is_pane_transitioning(SIDE_PANE_KEY));
    assert_eq!(step_frame(&mut overlay_rt, 1.0 / 60.0), DirtyFlags::NONE);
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
            let dirty =
                step_tree_view_animations_dirty(state.tree.get_mut(), dt, ctx.motion_policy());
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
    let _ = step_frame(&mut rt, 1.0 / 60.0);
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
    let _ = step_frame(&mut rt, 0.06);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::PAINT);
    assert!(!rt.state().last_tick_dirty.contains(DirtyFlags::LAYOUT));
    let mid_angle = rt.state().tree.borrow().chevron_angle_deg(1);
    assert!(mid_angle > 0.0 && mid_angle < 90.0);

    // 收敛帧返回最后一次 DirtyFlags::PAINT 并清空活跃表，下一帧严格 DirtyFlags::NONE。
    let _ = step_frame(&mut rt, 0.20);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::PAINT);
    assert_eq!(rt.state().tree.borrow().active_chevron_animation_count(), 0);
    assert!((rt.state().tree.borrow().chevron_angle_deg(1) - 90.0).abs() < 1e-4);

    let _ = step_frame(&mut rt, 1.0 / 60.0);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::NONE);

    // 减弱动画模式：收起节点 1 在 0ms 瞬切回 0° 且下一帧严格 DirtyFlags::NONE。
    rt.set_motion_policy(MotionPolicy::reduced());
    assert!(
        rt.state_mut()
            .tree
            .get_mut()
            .toggle_expanded(1, &roots, demo_tree_children)
    );
    let _ = step_frame(&mut rt, 0.0);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::PAINT);
    assert_eq!(rt.state().tree.borrow().active_chevron_animation_count(), 0);
    assert!((rt.state().tree.borrow().chevron_angle_deg(1) - 0.0).abs() < 1e-4);

    let _ = step_frame(&mut rt, 1.0 / 60.0);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::NONE);
}

#[test]
fn tree_view_loading_policy_inheritance_discrete_wake_and_skeleton_cancel() {
    use unbound_app::LoadingFeedbackPolicy;

    let mut rt = AppRuntime::new(TreeChevronApp, Vec2::new(400.0, 400.0));
    rt.set_loading_feedback_policy(LoadingFeedbackPolicy::new(400, 200));
    rt.frame(0.0);

    // 确认 TreeViewState 自动继承运行时全局 LoadingFeedbackPolicy。
    assert_eq!(
        rt.state().tree.borrow().loading_feedback_policy(),
        LoadingFeedbackPolicy::new(400, 200)
    );

    // 展开未加载且正在异步加载的节点 1：进入 PendingDelay，400ms 内保持 0-FPS 离散唤醒。
    let loading_roots = vec![
        TreeRow::new(1, 0, true)
            .with_loaded(false)
            .with_loading(true),
        TreeRow::new(4, 0, false),
    ];
    {
        let tree = rt.state_mut().tree.get_mut();
        tree.rebuild(&loading_roots, |_| Vec::new());
        assert!(tree.set_expanded(1, true, &loading_roots, |_| Vec::new()));
        tree.snap_chevron_animations();
    }
    rt.invalidate();
    rt.frame(0.0);
    assert_eq!(rt.state().tree.borrow().next_discrete_wake_ms(), Some(400));
    assert!(!rt.has_active_animations());
    assert!(rt.next_wake_in().is_some());

    // 推进 100ms（仍在 PendingDelay 内）：不触发无谓重绘。
    step_frame(&mut rt, 0.10);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::NONE);
    assert_eq!(rt.state().tree.borrow().next_discrete_wake_ms(), Some(300));

    // 推进至 400ms 跨过延迟阈值：显现 3 行骨架并返回 DirtyFlags::PAINT。
    step_frame(&mut rt, 0.30);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::PAINT);
    let desc = TreeViewDesc::new(Rect::new(0.0, 0.0, 300.0, 400.0));
    assert_eq!(
        rt.state().tree.borrow().active_skeleton_rows(&desc).len(),
        3
    );

    // 加载中折叠节点 1：立即销毁门控并零等待取消占位。
    assert!(
        rt.state_mut()
            .tree
            .get_mut()
            .set_expanded(1, false, &loading_roots, |_| Vec::new())
    );
    rt.state_mut().tree.get_mut().snap_all_animations();
    assert_eq!(rt.state().tree.borrow().active_loading_gate_count(), 0);
    assert!(
        rt.state()
            .tree
            .borrow()
            .active_skeleton_rows(&desc)
            .is_empty()
    );
    step_frame(&mut rt, 1.0 / 60.0);
    assert_eq!(rt.state().last_tick_dirty, DirtyFlags::NONE);
}

#[test]
fn collapsible_split_pane_forwards_handle_double_click_and_preserves_default_reset() {
    use std::sync::atomic::AtomicU32;

    // 1. 未设置自定义回调时，可折叠分栏展开静息态双击分隔条保持复位至 0.5 的默认行为。
    let default_app = DeclarativeSplitApp::new(SplitSide::First, true, 0.35, true);
    let default_ratio = Arc::clone(&default_app.shared_ratio);
    let default_commits = Arc::clone(&default_app.commit_log);
    let mut default_rt = AppRuntime::new(default_app, Vec2::new(1000.0, 600.0));
    default_rt.frame(0.0);

    let default_center = default_rt.widget_rect(SPACER_KEY).expect("spacer").center();
    default_rt.pointer_move(default_center);
    default_rt.pointer_down(default_center, PointerButton::Left);
    default_rt.pointer_up(default_center, PointerButton::Left);
    default_rt.frame(0.05);
    default_rt.pointer_down(default_center, PointerButton::Left);
    default_rt.pointer_up(default_center, PointerButton::Left);
    default_rt.frame(1.0 / 60.0);

    assert!(
        (*default_ratio.lock().expect("lock") - 0.5).abs() < 1e-4,
        "default collapsible_split_pane double-click must reset ratio to 0.5"
    );
    assert_eq!(default_commits.lock().expect("lock").len(), 1);

    // 2. 设置自定义双击回调后，展开静息态经由 split_pane_with 完整透传并跳过 0.5 复位。
    let expanded_calls = Arc::new(AtomicU32::new(0));
    let expanded_calls_c = Arc::clone(&expanded_calls);
    let expanded_app = DeclarativeSplitApp::new(SplitSide::First, true, 0.35, true)
        .with_handle_double_click(move || {
            expanded_calls_c.fetch_add(1, Ordering::Relaxed);
        });
    let expanded_ratio = Arc::clone(&expanded_app.shared_ratio);
    let expanded_commits = Arc::clone(&expanded_app.commit_log);
    let mut expanded_rt = AppRuntime::new(expanded_app, Vec2::new(1000.0, 600.0));
    expanded_rt.frame(0.0);

    let expanded_center = expanded_rt
        .widget_rect(SPACER_KEY)
        .expect("expanded spacer")
        .center();
    expanded_rt.pointer_move(expanded_center);
    expanded_rt.pointer_down(expanded_center, PointerButton::Left);
    expanded_rt.pointer_up(expanded_center, PointerButton::Left);
    expanded_rt.frame(0.05);
    expanded_rt.pointer_down(expanded_center, PointerButton::Left);
    expanded_rt.pointer_up(expanded_center, PointerButton::Left);
    expanded_rt.frame(1.0 / 60.0);

    assert_eq!(
        expanded_calls.load(Ordering::Relaxed),
        1,
        "expanded collapsible_split_pane must forward on_handle_double_click"
    );
    assert!(
        (*expanded_ratio.lock().expect("lock") - 0.35).abs() < 1e-4,
        "custom double-click on expanded collapsible_split_pane must not reset ratio to 0.5"
    );
    assert!(expanded_commits.lock().expect("lock").is_empty());

    // 3. 紧凑折叠态（collapsed_extent > 0.0，走 with_gutter_rect 分支）同样完整透传双击回调。
    let compact_calls = Arc::new(AtomicU32::new(0));
    let compact_calls_c = Arc::clone(&compact_calls);
    let compact_app = DeclarativeSplitApp::new(SplitSide::First, true, 0.35, false)
        .with_collapsed_extent(48.0)
        .with_handle_double_click(move || {
            compact_calls_c.fetch_add(1, Ordering::Relaxed);
        });
    let compact_ratio = Arc::clone(&compact_app.shared_ratio);
    let compact_commits = Arc::clone(&compact_app.commit_log);
    let mut compact_rt = AppRuntime::new(compact_app, Vec2::new(1000.0, 600.0));
    compact_rt.frame(0.0);

    let compact_center = compact_rt
        .widget_rect(SPACER_KEY)
        .expect("compact spacer")
        .center();
    compact_rt.pointer_move(compact_center);
    compact_rt.pointer_down(compact_center, PointerButton::Left);
    compact_rt.pointer_up(compact_center, PointerButton::Left);
    compact_rt.frame(0.05);
    compact_rt.pointer_down(compact_center, PointerButton::Left);
    compact_rt.pointer_up(compact_center, PointerButton::Left);
    compact_rt.frame(1.0 / 60.0);

    assert_eq!(
        compact_calls.load(Ordering::Relaxed),
        1,
        "compact collapsible_split_pane must forward on_handle_double_click via gutter_rect branch"
    );
    assert!(
        (*compact_ratio.lock().expect("lock") - 0.35).abs() < 1e-4,
        "custom double-click on compact collapsible_split_pane must not reset ratio to 0.5"
    );
    assert!(compact_commits.lock().expect("lock").is_empty());
}
