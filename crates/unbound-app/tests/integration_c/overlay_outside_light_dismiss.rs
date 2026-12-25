//! 浮层/下拉菜单外部点击自动轻关闭无头集成回归测试：
//! 1. `Flyout(Popover)` + 内嵌 `SelectDesc` + 后挂载 `FloatingSurface(FloatingChrome)` 组合：
//!    - 点 `Select` 外但在 `Flyout` 内仅关闭 `Select`，保留 `Flyout`；
//!    - 点 `Flyout` 外（分别测左键、右键、中键）两者全关并派发 `AppEvent::OverlayDismissed`，
//!      且右键/中键触发轻退时不吞噬后续事件路由；
//!    - 点 `FloatingSurface` 自身区域同样关闭下层 `Flyout`；
//! 2. 冷却期内快速点击外部正常触发轻退；
//! 3. 点击可见 `Toast` 自身保持 ADR-0150 交互保护不关下层 `Popover`，点击 `Toast` 外空白处正常关闭。

use std::cell::RefCell;

use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, FloatingSurfaceDesc,
    FlyoutDesc, FlyoutSizing, NoticeHostConfig, ViewBuilder,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, RectAnchor, Vec2};
use unbound_widgets::overlay::Placement;
use unbound_widgets::{
    ButtonDesc, NoticeEntry, NoticeManager, OverlayMotionKind, SelectDesc, SelectState,
};

const TRIGGER_KEY: u64 = 0x9100_0001;
const FLYOUT_KEY: u64 = 0x9100_0002;
const FLYOUT_COL_KEY: u64 = 0x9100_0003;
const SELECT_KEY: u64 = 0x9100_0004;
const FLYOUT_PAD_KEY: u64 = 0x9100_0005;
const FLOATING_CHROME_KEY: u64 = 0x9100_0006;
const FLOATING_BTN_KEY: u64 = 0x9100_0007;
const NOTICE_HOST_KEY: u64 = 0x9100_0008;

struct DismissRegressionState {
    flyout_open: bool,
    mount_floating_chrome: bool,
    dismissed_overlays: Vec<u64>,
    right_downs: usize,
    middle_downs: usize,
    notice_manager: RefCell<NoticeManager>,
}

impl Default for DismissRegressionState {
    fn default() -> Self {
        Self {
            flyout_open: false,
            mount_floating_chrome: false,
            dismissed_overlays: Vec::new(),
            right_downs: 0,
            middle_downs: 0,
            notice_manager: RefCell::new(NoticeManager::new()),
        }
    }
}

struct DismissRegressionApp;

impl Application for DismissRegressionApp {
    type State = DismissRegressionState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DismissRegressionState::default()
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.button(
            TRIGGER_KEY,
            ButtonDesc::new(Rect::new(40.0, 40.0, 120.0, 32.0), "Open Flyout"),
        );

        if state.flyout_open {
            ui.flyout_simple(
                FLYOUT_KEY,
                FlyoutDesc::anchored(TRIGGER_KEY, Placement::BottomStart)
                    .with_sizing(FlyoutSizing::fixed(260.0, 180.0))
                    .with_motion(OverlayMotionKind::None),
                |pop| {
                    pop.column(FLYOUT_COL_KEY, |col| {
                        col.select(
                            SELECT_KEY,
                            SelectDesc::new(
                                Rect::new(0.0, 0.0, 200.0, 32.0),
                                vec!["Alpha".into(), "Beta".into(), "Gamma".into()],
                            )
                            .selected(0),
                        );
                        col.button(
                            FLYOUT_PAD_KEY,
                            ButtonDesc::new(Rect::new(0.0, 0.0, 200.0, 32.0), "Inside Flyout"),
                        );
                    });
                },
            );
        }

        // 后挂载的 FloatingSurface（FloatingChrome）：order 高于 Flyout(Popover)。
        if state.mount_floating_chrome {
            let desc = FloatingSurfaceDesc::row(Vec2::new(620.0, 60.0));
            ui.floating_surface(FLOATING_CHROME_KEY, desc, |fs| {
                fs.button(
                    FLOATING_BTN_KEY,
                    ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Chrome Action"),
                );
            });
        }

        let mut mgr = state.notice_manager.borrow_mut();
        let _ = ui.notice_host(NOTICE_HOST_KEY, &mut mgr, NoticeHostConfig::default());
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } if node == TRIGGER_KEY => {
                state.flyout_open = true;
                EventOutcome::new(DirtyFlags::ALL)
            }
            AppEvent::OverlayDismissed { node } => {
                state.dismissed_overlays.push(node);
                if node == FLYOUT_KEY {
                    state.flyout_open = false;
                }
                EventOutcome::new(DirtyFlags::ALL)
            }
            AppEvent::PointerDown {
                button: PointerButton::Right,
                ..
            } => {
                state.right_downs += 1;
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::PointerDown {
                button: PointerButton::Middle,
                ..
            } => {
                state.middle_downs += 1;
                EventOutcome::new(DirtyFlags::NONE)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }
}

fn select_is_open(rt: &mut AppRuntime<DismissRegressionApp>) -> bool {
    rt.with_state::<SelectState, _>(SELECT_KEY, |s| s.open)
}

fn open_flyout_and_select_with_late_chrome(rt: &mut AppRuntime<DismissRegressionApp>) {
    // 1. 先打开 Flyout(Popover)
    rt.state_mut().flyout_open = true;
    rt.state_mut().mount_floating_chrome = false;
    rt.state_mut().dismissed_overlays.clear();
    rt.invalidate();
    let _ = rt.frame(0.016);

    // 2. 点击内嵌 Select 触发器展开下拉弹层
    let select_center = rt
        .widget_rect(SELECT_KEY)
        .expect("embedded Select must have layout rect")
        .center();
    let _ = rt.pointer_down(select_center, PointerButton::Left);
    let _ = rt.pointer_up(select_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(select_is_open(rt), "embedded Select popup must be open");

    // 3. 后挂载 FloatingSurface(FloatingChrome)，使其在 OverlayStack 中 order 高于 Flyout
    rt.state_mut().mount_floating_chrome = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert!(rt.state().flyout_open);
    assert!(select_is_open(rt));
}

#[test]
fn flyout_with_embedded_select_and_late_floating_chrome_dismisses_across_buttons() {
    let mut rt = AppRuntime::new(DismissRegressionApp, Vec2::new(960.0, 640.0));
    rt.set_motion_policy(unbound_anim::MotionPolicy::disabled());
    let _ = rt.frame(0.016);

    let blank_outside = Vec2::new(880.0, 560.0);

    // 场景 A：点 Select 外但在 Flyout 内（左键）-> 仅关闭 Select，保留 Flyout。
    open_flyout_and_select_with_late_chrome(&mut rt);
    let inside_flyout_outside_select = rt
        .widget_rect(FLYOUT_PAD_KEY)
        .expect("inside flyout pad button must exist")
        .center();
    let _ = rt.pointer_down(inside_flyout_outside_select, PointerButton::Left);
    let _ = rt.pointer_up(inside_flyout_outside_select, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(
        !select_is_open(&mut rt),
        "clicking inside Flyout outside Select must close Select"
    );
    assert!(
        rt.state().flyout_open,
        "clicking inside Flyout outside Select must keep Flyout open"
    );
    assert!(rt.state().dismissed_overlays.is_empty());

    // 场景 B：点 Flyout 外（分别测左键、右键、中键）-> Select 与 Flyout 全部关闭并派发 OverlayDismissed，
    // 且右键/中键不被吞噬，后续事件正常路由。
    for button in [
        PointerButton::Left,
        PointerButton::Right,
        PointerButton::Middle,
    ] {
        open_flyout_and_select_with_late_chrome(&mut rt);
        let right_before = rt.state().right_downs;
        let middle_before = rt.state().middle_downs;

        let _ = rt.pointer_down(blank_outside, button);
        let _ = rt.pointer_up(blank_outside, button);
        let _ = rt.frame(0.016);

        assert!(
            !select_is_open(&mut rt),
            "outside {button:?} click must close embedded Select"
        );
        assert!(
            !rt.state().flyout_open,
            "outside {button:?} click must close Flyout even under higher FloatingChrome"
        );
        assert_eq!(
            rt.state().dismissed_overlays,
            vec![FLYOUT_KEY],
            "outside {button:?} click must dispatch OverlayDismissed for Flyout"
        );
        if button == PointerButton::Right {
            assert_eq!(
                rt.state().right_downs,
                right_before + 1,
                "right-click outside dismiss must not swallow subsequent right-click routing"
            );
        }
        if button == PointerButton::Middle {
            assert_eq!(
                rt.state().middle_downs,
                middle_before + 1,
                "middle-click outside dismiss must not swallow subsequent middle-click routing"
            );
        }
    }

    // 场景 C：点击 FloatingSurface(FloatingChrome) 自身按钮区域 -> 同样关闭下层 Flyout。
    open_flyout_and_select_with_late_chrome(&mut rt);
    let chrome_btn_center = rt
        .widget_rect(FLOATING_BTN_KEY)
        .expect("FloatingChrome button must have layout rect")
        .center();
    let _ = rt.pointer_down(chrome_btn_center, PointerButton::Left);
    let _ = rt.pointer_up(chrome_btn_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(!select_is_open(&mut rt));
    assert!(!rt.state().flyout_open);
    assert_eq!(rt.state().dismissed_overlays, vec![FLYOUT_KEY]);
}

#[test]
fn fast_outside_click_during_left_click_cooldown_dismisses_flyout_and_select() {
    let mut rt = AppRuntime::new(DismissRegressionApp, Vec2::new(960.0, 640.0));
    rt.set_motion_policy(unbound_anim::MotionPolicy::disabled());
    rt.set_single_click_cooldown_ms(120);
    let _ = rt.frame(0.016);

    let trigger_center = rt
        .widget_rect(TRIGGER_KEY)
        .expect("trigger button rect must exist")
        .center();
    let blank_outside = Vec2::new(880.0, 560.0);

    // 点击触发按钮打开 Flyout（写入左键冷却锚点）。
    let _ = rt.pointer_down(trigger_center, PointerButton::Left);
    let _ = rt.frame(0.010);
    let _ = rt.pointer_up(trigger_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(rt.state().flyout_open);

    // 仅过 20ms（远小于 120ms 冷却期）即快速点击外部空白处：不得被冷却期吞噬，必须正常轻退。
    let _ = rt.frame(0.020);
    let _ = rt.pointer_down(blank_outside, PointerButton::Left);
    let _ = rt.pointer_up(blank_outside, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(
        !rt.state().flyout_open,
        "fast outside click during cooldown must dismiss open Flyout"
    );
    assert_eq!(rt.state().dismissed_overlays, vec![FLYOUT_KEY]);
}

#[test]
fn toast_hit_preserves_popover_per_adr0150_while_outside_blank_dismisses_popover() {
    let mut rt = AppRuntime::new(DismissRegressionApp, Vec2::new(960.0, 640.0));
    rt.set_motion_policy(unbound_anim::MotionPolicy::disabled());
    let _ = rt.frame(0.016);

    // 先打开 Flyout(Popover)，再推入顶层可见 Toast（order 高于 Flyout）。
    rt.state_mut().flyout_open = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    {
        let mut mgr = rt.state().notice_manager.borrow_mut();
        mgr.push(
            NoticeEntry::system_banner(9001, "Toast Guard", "Click toast vs outside")
                .with_anchor(RectAnchor::TopCenter),
        );
    }
    rt.invalidate();
    let _ = rt.frame(0.016);

    let toast_bounds = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.kind == unbound_widgets::overlay::OverlayKind::Toast)
        .expect("visible Toast must be registered in OverlayStack")
        .bounds;
    assert!(!toast_bounds.is_empty());

    // 1. 点击可见 Toast 自身区域：维持 ADR-0150 保护契约，不关闭下层 Flyout(Popover)。
    let toast_center = toast_bounds.center();
    let _ = rt.pointer_down(toast_center, PointerButton::Left);
    let _ = rt.pointer_up(toast_center, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(
        rt.state().flyout_open,
        "clicking visible Toast itself must preserve lower Popover per ADR-0150"
    );
    assert!(rt.state().dismissed_overlays.is_empty());

    // 2. 点击 Toast 与 Flyout 之外的空白处：Toast 透明跳过，下层 Flyout 正常轻退。
    let blank_outside = Vec2::new(880.0, 560.0);
    assert!(!toast_bounds.contains_point(blank_outside));
    let _ = rt.pointer_down(blank_outside, PointerButton::Left);
    let _ = rt.pointer_up(blank_outside, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(
        !rt.state().flyout_open,
        "clicking outside both Toast and Popover must dismiss lower Popover"
    );
    assert_eq!(rt.state().dismissed_overlays, vec![FLYOUT_KEY]);
}
