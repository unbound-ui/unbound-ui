//! `ScaleOsd` 运行时托管生命周期、交互闭环、`Ctrl+滚轮` 画布优先仲裁与多窗独立性集成测试（ADR-0081 / #1008）。

use unbound_app::prelude::*;
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome,
    MANAGED_SCALE_OSD_KEY, Modifiers, RectAnchor, ScaleOsdConfig, ScaleOsdFrame, ViewBuilder,
};
use unbound_widgets::overlay::OverlayEntry;

const BG_BUTTON_KEY: u64 = 0x5343_414C_4501;
const CANVAS_KEY: u64 = 0x5343_414C_4502;
const CUSTOM_VIEWPORT_KEY: u64 = 0x5343_414C_4503;
const MODAL_OVERLAY_KEY: u64 = 0x5343_414C_4504;

#[derive(Default)]
struct TestState {
    bg_clicks: u32,
    canvas_wheel_events: u32,
    viewport_wheel_events: u32,
    consume_canvas_wheel: bool,
    show_custom_viewport: bool,
    scale_changed_events: Vec<f32>,
}

#[derive(Default)]
struct ScaleOsdTestApp {
    consume_canvas_wheel: bool,
    custom_draw_takeover: bool,
    show_custom_viewport: bool,
}

impl Application for ScaleOsdTestApp {
    type State = TestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        TestState {
            consume_canvas_wheel: self.consume_canvas_wheel,
            show_custom_viewport: self.show_custom_viewport,
            ..Default::default()
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } if node == BG_BUTTON_KEY => {
                state.bg_clicks += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::UiScaleChanged { scale } => {
                state.scale_changed_events.push(scale);
                EventOutcome::default()
            }
            AppEvent::Wheel {
                target: Some(node),
                delta,
                ..
            } if node == CANVAS_KEY => {
                state.canvas_wheel_events += 1;
                if state.consume_canvas_wheel {
                    ctx.consume_scroll(delta);
                    EventOutcome::stopping(DirtyFlags::PAINT)
                } else {
                    EventOutcome::default()
                }
            }
            AppEvent::Wheel {
                target: Some(node), ..
            } if node == CUSTOM_VIEWPORT_KEY => {
                state.viewport_wheel_events += 1;
                EventOutcome::stopping(DirtyFlags::PAINT)
            }
            _ => EventOutcome::default(),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        // 可选交互式自定义 GPU 视口（位于左上 300x300 区域）。
        if state.show_custom_viewport {
            let desc = CustomViewportDesc::new(ViewportId::new(1))
                .with_size(Vec2::new(300.0, 300.0))
                .with_interactive(true);
            view.custom_viewport(CUSTOM_VIEWPORT_KEY, desc);
            return;
        }
        if state.consume_canvas_wheel {
            // 左侧画布区域（用于测试 Ctrl+滚轮 消费优先仲裁），与右侧普通区域无重叠。
            view.button(
                CANVAS_KEY,
                ButtonDesc::new(Rect::new(20.0, 20.0, 300.0, 300.0), "Canvas"),
            );
            view.button(
                BG_BUTTON_KEY,
                ButtonDesc::new(Rect::new(400.0, 20.0, 560.0, 540.0), "Background Action"),
            );
        } else {
            // 全宽业务按钮（覆盖窗口外部点击与中心胶囊后方区域）。
            view.button(
                BG_BUTTON_KEY,
                ButtonDesc::new(
                    Rect::new(0.0, 0.0, view.ctx.viewport.x, view.ctx.viewport.y),
                    "Background Action",
                ),
            );
        }
    }

    fn draw_scale_osd(
        &mut self,
        _state: &Self::State,
        frame: &ScaleOsdFrame,
        _view: &mut ViewBuilder<'_>,
    ) -> bool {
        // 记录回调被触发次数通过返回值与 state 无关，这里直接返回配置值。
        let _ = frame.formatted_percentage();
        self.custom_draw_takeover
    }
}

fn new_runtime(app: ScaleOsdTestApp) -> AppRuntime<ScaleOsdTestApp> {
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    let _ = rt.frame(0.0);
    rt
}

#[test]
fn silent_sync_same_value_and_boundary_wake_semantics() {
    let mut rt = new_runtime(ScaleOsdTestApp::default());
    rt.set_reduced_motion(true);

    // 1. 冷启动静默同步：更新缩放比与视口，但不唤醒 ScaleOsd。
    let silent = rt.context_mut().set_ui_scale_silent(1.5);
    assert!((silent - 1.5).abs() < 1e-4);
    assert!(!rt.context().is_scale_osd_visible());
    assert_eq!(rt.context().scale_osd_remaining, 0.0);
    let report = rt.frame(0.0);
    assert!(
        !report
            .backdrops
            .iter()
            .any(|b| b.node == MANAGED_SCALE_OSD_KEY),
        "silent sync must not emit ScaleOsd backdrop"
    );
    assert!(
        rt.semantics().get(MANAGED_SCALE_OSD_KEY).is_none(),
        "silent sync must not emit ScaleOsd semantic node"
    );

    // 2. 传入相同缩放值不无故闪现。
    let same = rt.context_mut().set_ui_scale(1.5);
    assert!((same - 1.5).abs() < 1e-4);
    assert!(!rt.context().is_scale_osd_visible());

    // 3. 缩放值实际变更时唤醒 ScaleOsd，并自动发射 OverlaySurface、背板与语义播报。
    let changed = rt.context_mut().set_ui_scale(1.75);
    assert!((changed - 1.75).abs() < 1e-4);
    assert!(rt.context().is_scale_osd_visible());
    assert!(rt.context().scale_osd_remaining > 1.0);
    let report = rt.frame(0.0);
    assert!(
        report
            .backdrops
            .iter()
            .any(|b| b.node == MANAGED_SCALE_OSD_KEY),
        "visible ScaleOsd should emit acrylic backdrop request"
    );
    let sem = rt
        .semantics()
        .get(MANAGED_SCALE_OSD_KEY)
        .expect("visible ScaleOsd should publish a11y status node");
    assert_eq!(sem.value, "175%");

    // 4. 撞击 100% 下限边界与 350% 上限边界时，step_ui_scale 仍唤醒浮层。
    let _ = rt.context_mut().set_ui_scale_silent(1.0);
    rt.context_mut().dismiss_scale_osd();
    assert!(!rt.context().is_scale_osd_visible());
    let at_min = rt.context_mut().step_ui_scale(-1);
    assert!((at_min - 1.0).abs() < 1e-4);
    assert!(
        rt.context().is_scale_osd_visible(),
        "hitting 100% min boundary via step_ui_scale must still wake ScaleOsd"
    );

    let _ = rt.context_mut().set_ui_scale_silent(3.5);
    rt.context_mut().dismiss_scale_osd();
    assert!(!rt.context().is_scale_osd_visible());
    let at_max = rt.context_mut().step_ui_scale(1);
    assert!((at_max - 3.5).abs() < 1e-4);
    assert!(
        rt.context().is_scale_osd_visible(),
        "hitting 350% max boundary via step_ui_scale must still wake ScaleOsd"
    );
}

#[test]
fn auto_fade_out_1600ms_and_reduced_motion_behavior() {
    let mut rt = new_runtime(ScaleOsdTestApp::default());
    rt.set_reduced_motion(false);

    let _ = rt.context_mut().set_ui_scale(1.25);
    assert!(rt.context().is_scale_osd_visible());
    assert!(rt.context().is_scale_osd_animating());

    // 淡入至 1.0 不透明度。
    let _ = rt.frame(0.15);
    assert!((rt.context().scale_osd_opacity() - 1.0).abs() < 1e-4);
    assert!(rt.context().is_scale_osd_visible());

    // 推进剩余主倒计时至 1.6s 到期，进入平滑淡出阶段。
    let _ = rt.frame(1.46);
    assert!(rt.context().is_scale_osd_visible());
    assert!(rt.context().is_scale_osd_animating());
    // 再推进一半淡出时长，不透明度处于 (0, 1) 之间。
    let _ = rt.frame(0.11);
    let mid_opacity = rt.context().scale_osd_opacity();
    assert!(
        mid_opacity > 0.0 && mid_opacity < 1.0,
        "expected smooth fade-out opacity between 0 and 1, got {mid_opacity}"
    );

    // 淡出完成后彻底隐藏并停止动画保活。
    let _ = rt.frame(0.2);
    assert!(!rt.context().is_scale_osd_visible());
    assert!(!rt.context().is_scale_osd_animating());
    assert_eq!(rt.context().scale_osd_opacity(), 0.0);

    // 减弱动画模式：瞬间 1.0，1.6s 后瞬间隐藏。
    rt.set_reduced_motion(true);
    let _ = rt.context_mut().set_ui_scale(1.5);
    assert!((rt.context().scale_osd_opacity() - 1.0).abs() < 1e-4);
    let _ = rt.frame(1.6);
    assert!(!rt.context().is_scale_osd_visible());
    assert_eq!(rt.context().scale_osd_opacity(), 0.0);
}

#[test]
fn hover_pauses_countdown_800ms_exit_and_window_blur_resumes() {
    let mut rt = new_runtime(ScaleOsdTestApp::default());
    rt.set_reduced_motion(true);

    let _ = rt.context_mut().set_ui_scale(1.25);
    let _ = rt.frame(0.0);
    let frame = rt.context().scale_osd_frame().expect("ScaleOsd visible");

    // 指针移入胶囊：暂停倒计时且停止动画保活。
    rt.pointer_move(frame.pill_rect.center());
    assert!(rt.context().scale_osd_state().is_hovered());
    assert!(!rt.context().is_scale_osd_animating());
    let paused_remaining = rt.context().scale_osd_state().remaining_ms();
    let _ = rt.frame(2.0);
    assert!(rt.context().is_scale_osd_visible());
    assert_eq!(
        rt.context().scale_osd_state().remaining_ms(),
        paused_remaining
    );

    // 指针移出胶囊：切入 800ms 短倒计时。
    rt.pointer_move(Vec2::new(5.0, 5.0));
    assert!(!rt.context().scale_osd_state().is_hovered());
    assert_eq!(rt.context().scale_osd_state().remaining_ms(), 800);
    assert!(rt.context().is_scale_osd_animating());
    let _ = rt.frame(0.5);
    assert!(rt.context().is_scale_osd_visible());
    let _ = rt.frame(0.35);
    assert!(!rt.context().is_scale_osd_visible());

    // 再次唤醒并悬停后触发窗口失焦：立即解除悬停并恢复倒计时。
    let _ = rt.context_mut().set_ui_scale(1.5);
    let _ = rt.frame(0.0);
    let frame = rt.context().scale_osd_frame().expect("ScaleOsd visible");
    rt.pointer_move(frame.pill_rect.center());
    assert!(rt.context().scale_osd_state().is_hovered());

    let _ = rt.set_window_focused(false);
    assert!(!rt.context().scale_osd_state().is_hovered());
    assert!(rt.context().is_scale_osd_animating());
    let _ = rt.frame(1.65);
    assert!(!rt.context().is_scale_osd_visible());
}

#[test]
fn pill_buttons_adjust_scale_and_consume_clicks_while_outside_click_passes_through() {
    let mut rt = new_runtime(ScaleOsdTestApp::default());
    rt.set_reduced_motion(true);

    let _ = rt.context_mut().set_ui_scale(1.25);
    let _ = rt.frame(0.0);
    let frame = rt.context().scale_osd_frame().expect("ScaleOsd visible");

    // 1. 点击 `+` 按钮：放大一档至 150%，且不透传到背景按钮。
    let clicks_before = rt.state().bg_clicks;
    rt.pointer_down(frame.zoom_in_rect.center(), PointerButton::Left);
    rt.pointer_up(frame.zoom_in_rect.center(), PointerButton::Left);
    assert!((rt.context().ui_scale - 1.5).abs() < 1e-4);
    assert_eq!(rt.state().bg_clicks, clicks_before);

    // 2. 点击 `-` 按钮：缩小一档回 125%，不透传。
    let _ = rt.frame(0.0);
    let frame = rt.context().scale_osd_frame().expect("ScaleOsd visible");
    rt.pointer_down(frame.zoom_out_rect.center(), PointerButton::Left);
    rt.pointer_up(frame.zoom_out_rect.center(), PointerButton::Left);
    assert!((rt.context().ui_scale - 1.25).abs() < 1e-4);
    assert_eq!(rt.state().bg_clicks, clicks_before);

    // 3. 点击中央复位区：恢复 100%，不透传。
    let _ = rt.frame(0.0);
    let frame = rt.context().scale_osd_frame().expect("ScaleOsd visible");
    rt.pointer_down(frame.reset_rect.center(), PointerButton::Left);
    rt.pointer_up(frame.reset_rect.center(), PointerButton::Left);
    assert!((rt.context().ui_scale - 1.0).abs() < 1e-4);
    assert_eq!(rt.state().bg_clicks, clicks_before);

    // 4. 在 100% 时点击外部业务区域：业务按钮正常收到点击，同时 ScaleOsd 立即收起。
    let outside = Vec2::new(40.0, 40.0);
    rt.pointer_down(outside, PointerButton::Left);
    rt.pointer_up(outside, PointerButton::Left);
    assert_eq!(
        rt.state().bg_clicks,
        clicks_before + 1,
        "clicking outside ScaleOsd must not block business click"
    );
    assert!(
        !rt.context().is_scale_osd_visible(),
        "clicking outside ScaleOsd must immediately dismiss under reduced motion"
    );
}

#[test]
fn escape_dismisses_scale_osd_without_breaking_modal_priority() {
    let mut rt = new_runtime(ScaleOsdTestApp::default());
    rt.set_reduced_motion(true);

    // 无模态时按 Esc 立即关闭 ScaleOsd。
    let _ = rt.context_mut().set_ui_scale(1.5);
    assert!(rt.context().is_scale_osd_visible());
    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    assert!(consumed);
    assert!(!rt.context().is_scale_osd_visible());

    // 同时存在模态浮层与 ScaleOsd 时：首按 Esc 先关模态，次按 Esc 再关 ScaleOsd。
    let _ = rt.context_mut().set_ui_scale(1.75);
    let _ = rt.open_overlay(OverlayEntry::modal(
        MODAL_OVERLAY_KEY,
        Rect::new(100.0, 100.0, 300.0, 200.0),
        unbound_input::ScopeId::from_raw(MODAL_OVERLAY_KEY),
    ));
    assert!(rt.overlays().stack().contains(MODAL_OVERLAY_KEY));
    assert!(rt.context().is_scale_osd_visible());

    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    assert!(
        !rt.overlays().stack().contains(MODAL_OVERLAY_KEY),
        "modal overlay must have higher Escape priority than ScaleOsd"
    );
    assert!(
        rt.context().is_scale_osd_visible(),
        "ScaleOsd should remain visible after first Escape closes modal"
    );

    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    assert!(
        !rt.context().is_scale_osd_visible(),
        "second Escape should dismiss ScaleOsd"
    );
}

#[test]
fn ctrl_wheel_canvas_and_3d_viewport_priority_and_config_toggle() {
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };

    // 1. 画布消费 Ctrl+滚轮：优先由画布处理，不触发全局 UI 缩放与 ScaleOsd。
    let mut rt_canvas = new_runtime(ScaleOsdTestApp {
        consume_canvas_wheel: true,
        ..Default::default()
    });
    rt_canvas.set_modifiers(ctrl);
    let _ = rt_canvas.wheel(Vec2::new(100.0, 100.0), Vec2::new(0.0, 1.0));
    assert_eq!(rt_canvas.state().canvas_wheel_events, 1);
    assert!((rt_canvas.context().ui_scale - 1.0).abs() < 1e-4);
    assert!(!rt_canvas.context().is_scale_osd_visible());

    // 2. 交互式自定义 GPU 视口消费 Ctrl+滚轮：不触发全局 UI 缩放与 ScaleOsd。
    let mut rt_vp = new_runtime(ScaleOsdTestApp {
        show_custom_viewport: true,
        ..Default::default()
    });
    rt_vp.set_modifiers(ctrl);
    let _ = rt_vp.wheel(Vec2::new(150.0, 150.0), Vec2::new(0.0, 1.0));
    assert!((rt_vp.context().ui_scale - 1.0).abs() < 1e-4);
    assert!(!rt_vp.context().is_scale_osd_visible());
    assert_eq!(
        rt_vp.state().viewport_wheel_events,
        1,
        "interactive custom viewport must receive wheel event"
    );

    // 3. 普通区域未消费 Ctrl+滚轮：回落全局 UI 缩放并唤醒 ScaleOsd。
    let _ = rt_canvas.wheel(Vec2::new(800.0, 450.0), Vec2::new(0.0, 1.0));
    assert!((rt_canvas.context().ui_scale - 1.25).abs() < 1e-4);
    assert!(rt_canvas.context().is_scale_osd_visible());

    // 4. 关闭 ctrl_wheel_zoom 配置后：普通区域 Ctrl+滚轮不再缩放全局 UI。
    rt_canvas.context_mut().dismiss_scale_osd();
    rt_canvas
        .context_mut()
        .set_scale_osd_config(ScaleOsdConfig::default().with_ctrl_wheel_zoom(false));
    let _ = rt_canvas.wheel(Vec2::new(800.0, 450.0), Vec2::new(0.0, 1.0));
    assert!((rt_canvas.context().ui_scale - 1.25).abs() < 1e-4);
    assert!(!rt_canvas.context().is_scale_osd_visible());

    // 5. ScaleOsdConfig::disabled() 同步关闭 ctrl_wheel_zoom：普通区域 Ctrl+滚轮不再缩放全局 UI 也不唤醒浮层。
    rt_canvas
        .context_mut()
        .set_scale_osd_config(ScaleOsdConfig::disabled());
    assert!(!rt_canvas.context().scale_osd_config().ctrl_wheel_zoom);
    let _ = rt_canvas.wheel(Vec2::new(800.0, 450.0), Vec2::new(0.0, 1.0));
    assert!((rt_canvas.context().ui_scale - 1.25).abs() < 1e-4);
    assert!(!rt_canvas.context().is_scale_osd_visible());
}

#[test]
fn multi_window_independence_disable_switch_fallback_and_custom_draw_hook() {
    // 1. 多窗独立性：窗口 1 缩放唤醒浮层不影响窗口 2。
    let mut win1 = new_runtime(ScaleOsdTestApp::default());
    let mut win2 = new_runtime(ScaleOsdTestApp::default());
    let _ = win1.context_mut().step_ui_scale(1);
    assert!(win1.context().is_scale_osd_visible());
    assert!((win1.context().ui_scale - 1.25).abs() < 1e-4);
    assert!(!win2.context().is_scale_osd_visible());
    assert!((win2.context().ui_scale - 1.0).abs() < 1e-4);

    // 2. 禁用开关：立即隐藏并阻止后续缩放唤醒。
    win1.context_mut().set_scale_osd_enabled(false);
    assert!(!win1.context().scale_osd_enabled());
    assert!(!win1.context().is_scale_osd_visible());
    let _ = win1.context_mut().step_ui_scale(1);
    assert!((win1.context().ui_scale - 1.5).abs() < 1e-4);
    assert!(!win1.context().is_scale_osd_visible());

    // 3. 关闭透明效果与高对比度主题：回退纯色底板（不提交亚克力 BackdropRequest）。
    win2.context_mut().set_transparency_enabled(false);
    win2.context_mut()
        .set_scale_osd_config(ScaleOsdConfig::default().with_anchor(RectAnchor::BottomRight));
    let _ = win2.context_mut().set_ui_scale(1.5);
    let report = win2.frame(0.0);
    assert!(
        !report
            .backdrops
            .iter()
            .any(|b| b.node == MANAGED_SCALE_OSD_KEY),
        "transparency_enabled=false must fall back to solid without acrylic backdrop"
    );
    assert!(
        win2.semantics().get(MANAGED_SCALE_OSD_KEY).is_some(),
        "solid fallback ScaleOsd must still render and publish a11y status"
    );

    // 4. 自定义外观渲染钩子：返回 true 时接管绘制并跳过默认 emit_scale_osd。
    let mut custom_rt = new_runtime(ScaleOsdTestApp {
        custom_draw_takeover: true,
        ..Default::default()
    });
    let _ = custom_rt.context_mut().set_ui_scale(2.0);
    let custom_report = custom_rt.frame(0.0);
    assert!(custom_rt.context().is_scale_osd_visible());
    assert!(
        !custom_report
            .backdrops
            .iter()
            .any(|b| b.node == MANAGED_SCALE_OSD_KEY),
        "custom draw_scale_osd returning true must suppress default ScaleOsd emission"
    );
    assert!(custom_rt.semantics().get(MANAGED_SCALE_OSD_KEY).is_none());
}

#[test]
fn scale_osd_pill_button_click_dispatches_ui_scale_changed_and_preserves_hover() {
    let mut rt = new_runtime(ScaleOsdTestApp::default());
    let _ = rt.context_mut().set_ui_scale(1.25);
    let _ = rt.frame(0.0);

    // 1. 点击 `+`：缩放升至 1.50，派发 AppEvent::UiScaleChanged { scale: 1.50 }，且换算后指针仍保持悬停。
    let frame_125 = rt.context().scale_osd_frame().expect("OSD visible at 125%");
    let plus_pt = frame_125.zoom_in_rect.center();
    let _ = rt.pointer_move(plus_pt);
    let _ = rt.pointer_down(plus_pt, PointerButton::Left);
    let _ = rt.pointer_up(plus_pt, PointerButton::Left);
    assert!((rt.context().ui_scale - 1.5).abs() < 1e-4);
    assert_eq!(rt.state().scale_changed_events.len(), 1);
    assert!((rt.state().scale_changed_events[0] - 1.5).abs() < 1e-4);
    assert!(
        rt.context().scale_osd_state().is_hovered(),
        "hover must stay active after pill zoom-in rescales pointer coordinates"
    );

    // 2. 点击复位区：缩放回到 1.00，派发 AppEvent::UiScaleChanged { scale: 1.0 }。
    let frame_150 = rt.context().scale_osd_frame().expect("OSD visible at 150%");
    let reset_pt = frame_150.reset_rect.center();
    let _ = rt.pointer_move(reset_pt);
    let _ = rt.pointer_down(reset_pt, PointerButton::Left);
    let _ = rt.pointer_up(reset_pt, PointerButton::Left);
    assert!((rt.context().ui_scale - 1.0).abs() < 1e-4);
    assert_eq!(rt.state().scale_changed_events.len(), 2);
    assert!((rt.state().scale_changed_events[1] - 1.0).abs() < 1e-4);

    // 3. 在 100% 下点击禁用的 `-`：缩放不变且不得派发多余的 UiScaleChanged 事件。
    let frame_100 = rt.context().scale_osd_frame().expect("OSD visible at 100%");
    let minus_pt = frame_100.zoom_out_rect.center();
    let _ = rt.pointer_move(minus_pt);
    let _ = rt.pointer_down(minus_pt, PointerButton::Left);
    let _ = rt.pointer_up(minus_pt, PointerButton::Left);
    assert!((rt.context().ui_scale - 1.0).abs() < 1e-4);
    assert_eq!(rt.state().scale_changed_events.len(), 2);
}
