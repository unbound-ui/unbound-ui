//! L2 无头集成测试：通过真实指针坐标流验证受控 `SplitPane` 分隔条拖拽、双钳制、
//! 等分磁吸、双击复位、顶部死区与外部受控权重回写同步。
//!
//! 本测试严禁手工伪造 `AppEvent::Drag`，全部交互严格经由
//! `pointer_move -> pointer_down(x, y) -> pointer_move(x', y') -> pointer_up` 真实坐标流驱动。

use std::sync::{Arc, Mutex};

use unbound_abi::RawNodeDesc;
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, EventOutcome, Modifiers, ViewBuilder,
};
use unbound_input::PointerButton;
use unbound_math::Vec2;
use unbound_widgets::SplitPane;

const SPLIT_KEY: u64 = 376;
const FIRST_KEY: u64 = SPLIT_KEY ^ 0x5350_4C54_5F31u64;
const SPACER_KEY: u64 = SPLIT_KEY ^ 0x5350_4C54_5F47u64;
const SECOND_KEY: u64 = SPLIT_KEY ^ 0x5350_4C54_5F32u64;

struct ControlledSplitState {
    ratio: f32,
}

struct ControlledSplitApp {
    initial_ratio: f32,
    handle_size: f32,
    top_dead_zone: f32,
    shared_ratio: Arc<Mutex<f32>>,
    preview_log: Arc<Mutex<Vec<f32>>>,
    commit_log: Arc<Mutex<Vec<f32>>>,
    on_handle_double_click: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// 共享分屏比例与回调日志类型别名。
type SharedRatio = Arc<Mutex<f32>>;
type RatioLog = Arc<Mutex<Vec<f32>>>;

impl ControlledSplitApp {
    fn new(
        initial_ratio: f32,
        handle_size: f32,
        top_dead_zone: f32,
    ) -> (Self, SharedRatio, RatioLog, RatioLog) {
        let shared_ratio = Arc::new(Mutex::new(initial_ratio));
        let preview_log = Arc::new(Mutex::new(Vec::new()));
        let commit_log = Arc::new(Mutex::new(Vec::new()));
        let app = Self {
            initial_ratio,
            handle_size,
            top_dead_zone,
            shared_ratio: Arc::clone(&shared_ratio),
            preview_log: Arc::clone(&preview_log),
            commit_log: Arc::clone(&commit_log),
            on_handle_double_click: None,
        };
        (app, shared_ratio, preview_log, commit_log)
    }

    fn with_handle_double_click(mut self, cb: impl Fn() + Send + Sync + 'static) -> Self {
        self.on_handle_double_click = Some(Arc::new(cb));
        self
    }
}

impl Application for ControlledSplitApp {
    type State = ControlledSplitState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ControlledSplitState {
            ratio: self.initial_ratio,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        // 同步外部写回的最新受控权重。
        let synced = *self.shared_ratio.lock().expect("lock");
        if (state.ratio - synced).abs() > 1e-6 {
            state.ratio = synced;
        }
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        // 外部受控比例作为单一事实源传入 `with_ratio`。
        let external_ratio = *self.shared_ratio.lock().expect("lock");
        let ratio = if (external_ratio - state.ratio).abs() > 1e-6 {
            external_ratio
        } else {
            state.ratio
        };
        let preview_log = Arc::clone(&self.preview_log);
        let commit_log = Arc::clone(&self.commit_log);
        let shared_ratio = Arc::clone(&self.shared_ratio);

        let mut split = SplitPane::horizontal()
            .with_ratio(ratio)
            .with_handle_size(self.handle_size)
            .with_top_dead_zone(self.top_dead_zone)
            .on_ratio_change(move |r| {
                preview_log.lock().expect("lock").push(r);
            })
            .on_ratio_commit(move |r| {
                *shared_ratio.lock().expect("lock") = r;
                commit_log.lock().expect("lock").push(r);
            });
        if let Some(cb) = &self.on_handle_double_click {
            let cb = Arc::clone(cb);
            split = split.on_handle_double_click(move || cb());
        }

        ui.split_pane_with(
            SPLIT_KEY,
            split,
            |first| {
                first.container(401, RawNodeDesc::container().size(1400.0, 40.0), |_| {});
            },
            |second| {
                second.container(402, RawNodeDesc::container().size(120.0, 40.0), |_| {});
            },
        );
    }
}

#[test]
fn real_pointer_drag_on_6px_divider_updates_preview_and_commits_on_release() {
    let (app, shared_ratio, preview_log, commit_log) = ControlledSplitApp::new(0.5, 6.0, 0.0);
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    let spacer = rt.widget_rect(SPACER_KEY).expect("spacer rect");
    assert!((spacer.width() - 6.0).abs() < 0.5);
    let start = spacer.center();
    assert!((start.x - 500.0).abs() < 0.5);

    // 真实坐标流：移至 6px 分隔条中心 -> 按下 -> 拖动至 x=650（先跨过 drag_slop 再移动到位）。
    rt.pointer_move(start);
    rt.pointer_down(start, PointerButton::Left);
    rt.pointer_move(Vec2::new(520.0, start.y));
    rt.pointer_move(Vec2::new(650.0, start.y));
    rt.frame(1.0 / 60.0);

    // 拖动过程中实时预览跟随，但松手前不得触发 commit。
    let first_during_drag = rt.widget_rect(FIRST_KEY).expect("first pane rect");
    assert!(
        (first_during_drag.width() - 647.0).abs() < 4.0,
        "live preview first pane should follow pointer near 647px, got {}",
        first_during_drag.width()
    );
    assert!(
        !preview_log.lock().expect("lock").is_empty(),
        "preview callback should fire during drag"
    );
    assert!(
        commit_log.lock().expect("lock").is_empty(),
        "commit callback must not fire before pointer release"
    );

    // 松手后触发单次提交并写回外部受控比例。
    rt.pointer_up(Vec2::new(650.0, start.y), PointerButton::Left);
    rt.frame(1.0 / 60.0);

    let commits = commit_log.lock().expect("lock");
    assert_eq!(commits.len(), 1, "release should fire exactly one commit");
    let committed = commits[0];
    assert!((committed - 647.0 / 994.0).abs() < 0.01);
    assert!((*shared_ratio.lock().expect("lock") - committed).abs() < 1e-5);

    // 再推进一帧验证受控同步保持稳定。
    rt.frame(1.0 / 60.0);
    let first_after = rt.widget_rect(FIRST_KEY).expect("first pane rect");
    assert!((first_after.width() - committed * 994.0).abs() < 1.5);
}

#[test]
fn real_pointer_drag_enforces_dual_clamping_ratio_min_pixels_and_degradation() {
    // 1. 宽视口（1000px，净宽 994px）：180/994=0.181 < 0.20，比例钳制 [0.20, 0.80] 主导。
    let (app_wide, _, _, commit_wide) = ControlledSplitApp::new(0.5, 6.0, 0.0);
    let mut rt_wide = AppRuntime::new(app_wide, Vec2::new(1000.0, 600.0));
    rt_wide.frame(0.0);
    let start = rt_wide.widget_rect(SPACER_KEY).expect("spacer").center();

    rt_wide.pointer_move(start);
    rt_wide.pointer_down(start, PointerButton::Left);
    rt_wide.pointer_move(Vec2::new(980.0, start.y));
    rt_wide.pointer_up(Vec2::new(980.0, start.y), PointerButton::Left);
    rt_wide.frame(1.0 / 60.0);
    assert!(
        (*commit_wide.lock().expect("lock").last().expect("commit") - 0.80).abs() < 1e-3,
        "wide viewport should clamp at max_ratio=0.80"
    );

    let right_spacer = rt_wide.widget_rect(SPACER_KEY).expect("spacer").center();
    rt_wide.pointer_move(right_spacer);
    rt_wide.pointer_down(right_spacer, PointerButton::Left);
    rt_wide.pointer_move(Vec2::new(10.0, right_spacer.y));
    rt_wide.pointer_up(Vec2::new(10.0, right_spacer.y), PointerButton::Left);
    rt_wide.frame(1.0 / 60.0);
    assert!(
        (*commit_wide.lock().expect("lock").last().expect("commit") - 0.20).abs() < 1e-3,
        "wide viewport should clamp at min_ratio=0.20"
    );

    // 2. 中等视口（600px，净宽 594px）：180/594=0.303 > 0.20，最小 180px 主导。
    let (app_mid, _, _, commit_mid) = ControlledSplitApp::new(0.5, 6.0, 0.0);
    let mut rt_mid = AppRuntime::new(app_mid, Vec2::new(600.0, 400.0));
    rt_mid.frame(0.0);
    let mid_start = rt_mid.widget_rect(SPACER_KEY).expect("spacer").center();
    rt_mid.pointer_move(mid_start);
    rt_mid.pointer_down(mid_start, PointerButton::Left);
    rt_mid.pointer_move(Vec2::new(20.0, mid_start.y));
    rt_mid.pointer_up(Vec2::new(20.0, mid_start.y), PointerButton::Left);
    rt_mid.frame(1.0 / 60.0);
    let first_mid = rt_mid.widget_rect(FIRST_KEY).expect("first pane");
    assert!(
        (first_mid.width() - 180.0).abs() < 1.5,
        "medium viewport should enforce 180px minimum pane width, got {}",
        first_mid.width()
    );
    assert!(
        (*commit_mid.lock().expect("lock").last().expect("commit") - 180.0 / 594.0).abs() < 1e-3
    );

    // 3. 窄视口（300px，净宽 294px）：2 * 180 = 360 > 294，自动退化为等分 147px。
    let (app_narrow, _, _, _) = ControlledSplitApp::new(0.5, 6.0, 0.0);
    let mut rt_narrow = AppRuntime::new(app_narrow, Vec2::new(300.0, 400.0));
    rt_narrow.frame(0.0);
    let narrow_start = rt_narrow.widget_rect(SPACER_KEY).expect("spacer").center();
    rt_narrow.pointer_move(narrow_start);
    rt_narrow.pointer_down(narrow_start, PointerButton::Left);
    rt_narrow.pointer_move(Vec2::new(280.0, narrow_start.y));
    rt_narrow.pointer_up(Vec2::new(280.0, narrow_start.y), PointerButton::Left);
    rt_narrow.frame(1.0 / 60.0);
    let first_narrow = rt_narrow.widget_rect(FIRST_KEY).expect("first pane");
    let second_narrow = rt_narrow.widget_rect(SECOND_KEY).expect("second pane");
    assert!((first_narrow.width() - 147.0).abs() < 1.5);
    assert!((second_narrow.width() - 147.0).abs() < 1.5);
}

#[test]
fn real_pointer_drag_magnetic_snap_double_click_reset_and_controlled_sync() {
    let (app, shared_ratio, _, commit_log) = ControlledSplitApp::new(0.35, 6.0, 40.0);
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    let spacer = rt.widget_rect(SPACER_KEY).expect("spacer");
    let start_x = spacer.center().x;

    // 1. 顶部死区验证（y=20 < 40）：拖动不得生效。
    rt.pointer_move(Vec2::new(start_x, 20.0));
    rt.pointer_down(Vec2::new(start_x, 20.0), PointerButton::Left);
    rt.pointer_move(Vec2::new(700.0, 20.0));
    rt.pointer_up(Vec2::new(700.0, 20.0), PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(
        commit_log.lock().expect("lock").is_empty(),
        "dragging inside top_dead_zone must be ignored"
    );

    // 2. 等分磁吸验证（handle=6px -> 阈值 12px）：拖至 x=508（距中线 500 仅 8px <= 12px）应吸附至 0.5。
    rt.pointer_move(Vec2::new(start_x, 300.0));
    rt.pointer_down(Vec2::new(start_x, 300.0), PointerButton::Left);
    rt.pointer_move(Vec2::new(508.0, 300.0));
    rt.pointer_up(Vec2::new(508.0, 300.0), PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(
        (*shared_ratio.lock().expect("lock") - 0.5).abs() < 1e-4,
        "drag within 2*gap of center must snap to 0.5, got {}",
        *shared_ratio.lock().expect("lock")
    );

    // 3. 拖离磁吸区至 x=720，再通过真实双击坐标流一键复位 0.5。
    let mid_x = rt.widget_rect(SPACER_KEY).expect("spacer").center().x;
    rt.pointer_move(Vec2::new(mid_x, 300.0));
    rt.pointer_down(Vec2::new(mid_x, 300.0), PointerButton::Left);
    rt.pointer_move(Vec2::new(720.0, 300.0));
    rt.pointer_up(Vec2::new(720.0, 300.0), PointerButton::Left);
    rt.frame(1.0 / 60.0);
    assert!(*shared_ratio.lock().expect("lock") > 0.70);

    // 推进 0.6s 避免与上次交互重叠，随后执行连续两次真实点击触发双击复位。
    rt.frame(0.6);
    let moved_center = Vec2::new(
        rt.widget_rect(SPACER_KEY).expect("spacer").center().x,
        300.0,
    );
    rt.pointer_move(moved_center);
    rt.pointer_down(moved_center, PointerButton::Left);
    rt.pointer_up(moved_center, PointerButton::Left);
    rt.frame(0.05);
    rt.pointer_down(moved_center, PointerButton::Left);
    rt.pointer_up(moved_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert!(
        (*shared_ratio.lock().expect("lock") - 0.5).abs() < 1e-4,
        "double click on divider must reset ratio to 0.5"
    );
    let first_reset = rt.widget_rect(FIRST_KEY).expect("first pane");
    let second_reset = rt.widget_rect(SECOND_KEY).expect("second pane");
    assert!((first_reset.width() - second_reset.width()).abs() < 1.0);

    // 4. 外部受控权重直接变更（模拟外部布局切换/撤销），下一帧应立即同步反映。
    *shared_ratio.lock().expect("lock") = 0.30;
    rt.state_mut().ratio = 0.30;
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    let first_synced = rt.widget_rect(FIRST_KEY).expect("first pane");
    assert!(
        (first_synced.width() - 0.30 * 994.0).abs() < 1.5,
        "external controlled ratio update must sync immediately, got {}",
        first_synced.width()
    );
}

#[test]
fn child_focus_arrow_keys_do_not_resize_enclosing_split_pane() {
    let (app, shared_ratio, change_log, commit_log) = ControlledSplitApp::new(0.40, 6.0, 0.0);
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    // 聚焦第二个子窗格（而非 SplitPane 分隔条自身），按下左右方向键绝不应触发分栏比例变更。
    let second_center = rt.widget_rect(SECOND_KEY).expect("second pane").center();
    rt.pointer_move(second_center);
    rt.pointer_down(second_center, PointerButton::Left);
    rt.pointer_up(second_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    rt.key(AppKey::Left, true, Modifiers::default());
    rt.key(AppKey::Right, true, Modifiers::default());
    rt.frame(1.0 / 60.0);

    assert!(
        (*shared_ratio.lock().expect("lock") - 0.40).abs() < 1e-4,
        "arrow keys on a focused child pane must not resize enclosing SplitPane"
    );
    assert!(
        change_log.lock().expect("lock").is_empty(),
        "no SplitPane ratio change expected when child holds focus"
    );
    assert!(
        commit_log.lock().expect("lock").is_empty(),
        "no SplitPane ratio commit expected when child holds focus"
    );
}

#[test]
fn custom_handle_double_click_overrides_default_reset_while_preserving_drag_and_keyboard() {
    use std::sync::atomic::{AtomicU32, Ordering};

    let (app, shared_ratio, preview_log, commit_log) = ControlledSplitApp::new(0.35, 6.0, 0.0);
    let double_click_calls = Arc::new(AtomicU32::new(0));
    let double_click_calls_c = Arc::clone(&double_click_calls);
    let shared_ratio_c = Arc::clone(&shared_ratio);
    let app = app.with_handle_double_click(move || {
        double_click_calls_c.fetch_add(1, Ordering::Relaxed);
        *shared_ratio_c.lock().expect("lock") = 0.28;
    });

    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    // 1. 真实双击分隔条：触发自定义双击回调并跳过均分 0.5 复位。
    let center = rt.widget_rect(SPACER_KEY).expect("spacer").center();
    rt.pointer_move(center);
    rt.pointer_down(center, PointerButton::Left);
    rt.pointer_up(center, PointerButton::Left);
    rt.frame(0.05);
    rt.pointer_down(center, PointerButton::Left);
    rt.pointer_up(center, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert_eq!(
        double_click_calls.load(Ordering::Relaxed),
        1,
        "custom double-click callback must fire once via split_pane_with"
    );
    assert!(
        commit_log.lock().expect("lock").is_empty(),
        "custom double-click override must skip default 0.5 reset commit"
    );
    assert!(
        preview_log.lock().expect("lock").is_empty(),
        "custom double-click override must skip default 0.5 reset preview"
    );
    assert!(
        (*shared_ratio.lock().expect("lock") - 0.28).abs() < 1e-4,
        "external controlled ratio set by custom callback must not be overwritten with 0.5"
    );
    let first_after_dbl = rt.widget_rect(FIRST_KEY).expect("first pane");
    assert!(
        (first_after_dbl.width() - 0.28 * 994.0).abs() < 1.5,
        "layout must reflect custom callback ratio 0.28, got {}",
        first_after_dbl.width()
    );

    // 2. 推进 0.6s 结束双击窗口后，单击拖拽仍正常预览与提交，不误触发双击回调。
    rt.frame(0.6);
    let drag_start = rt.widget_rect(SPACER_KEY).expect("spacer").center();
    rt.pointer_move(drag_start);
    rt.pointer_down(drag_start, PointerButton::Left);
    rt.pointer_move(Vec2::new(drag_start.x + 20.0, drag_start.y));
    rt.pointer_move(Vec2::new(640.0, drag_start.y));
    rt.pointer_up(Vec2::new(640.0, drag_start.y), PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert_eq!(double_click_calls.load(Ordering::Relaxed), 1);
    assert_eq!(commit_log.lock().expect("lock").len(), 1);
    assert!(*shared_ratio.lock().expect("lock") > 0.60);

    // 3. 分隔条保持焦点时，键盘方向键微调仍正常工作且不误触发双击回调。
    let ratio_before_key = *shared_ratio.lock().expect("lock");
    rt.key(AppKey::Right, true, Modifiers::default());
    rt.frame(1.0 / 60.0);
    assert!(
        *shared_ratio.lock().expect("lock") > ratio_before_key,
        "keyboard arrow nudge must still work when on_handle_double_click is set"
    );
    assert_eq!(double_click_calls.load(Ordering::Relaxed), 1);
}
