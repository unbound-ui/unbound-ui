//! ADR-0107 动画保活、控件 `tick` 协议与 `FramePacer` 节拍唤醒回归测试（L1/L2）。

use std::time::{Duration, Instant};

use unbound_app::{
    AnimationDemand, AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome,
    SettingsUpdateHero, ViewBuilder,
};
use unbound_icons::{AnimatedIconPreset, FluentIcon};
use unbound_math::{Rect, Vec2};
use unbound_platform::FramePacer;
use unbound_widgets::diff::SceneDiff;
use unbound_widgets::{
    AnimatedIconDesc, ProgressDesc, SettingsIconSlot, SpinnerDesc, TextInputDesc,
};

#[derive(Default)]
struct UpdateHeroApp {
    checking: bool,
}

impl Application for UpdateHeroApp {
    type State = bool;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        self.checking
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let hero = SettingsUpdateHero::new(
            SettingsIconSlot::fluent(FluentIcon::Sync),
            "Updates",
            "Ready to check",
            101,
            "Check for updates",
        )
        .with_checking(*state);
        view.settings_update_hero(100, hero);
    }
}

#[test]
fn settings_update_hero_checking_keeps_animating_without_pointer_and_stops_on_reduced_motion() {
    let mut rt = AppRuntime::new(UpdateHeroApp { checking: true }, Vec2::new(800.0, 600.0));
    let _first = rt.frame(0.0);
    assert!(
        rt.has_active_animations(),
        "checking SettingsUpdateHero must keep animations active without mouse input"
    );

    // 虚拟时钟推进无鼠标输入时，旋转图标与不确定进度条均持续产生图元变更。
    let _ = rt.tick_with_clock(0.05, 0.05);
    let second = rt.frame(0.0);
    assert!(
        !matches!(second.diff, SceneDiff::Identical),
        "virtual clock tick must advance animation primitives without pointer events"
    );
    assert!(
        rt.has_active_animations(),
        "keepalive must remain true across paint-only animation frames"
    );

    // 开启 reduced_motion 后停止保活并切回静止帧。
    rt.set_reduced_motion(true);
    let _ = rt.tick_with_clock(0.05, 0.05);
    let _ = rt.frame(0.0);
    let _ = rt.tick_with_clock(0.05, 0.05);
    let _ = rt.frame(0.0);
    assert!(
        !rt.has_active_animations(),
        "reduced_motion must stop continuous rotation keepalive"
    );
}

#[derive(Default)]
struct BuiltinAnimatedWidgetsApp;

impl Application for BuiltinAnimatedWidgetsApp {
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
        view.progress(
            201,
            ProgressDesc::new(Rect::new(0.0, 0.0, 200.0, 8.0)).indeterminate(),
        );
        view.spinner(202, SpinnerDesc::spinning(Rect::new(0.0, 0.0, 24.0, 24.0)));
        view.animated_icon(
            203,
            AnimatedIconDesc::new(Rect::new(0.0, 0.0, 24.0, 24.0))
                .with_preset(AnimatedIconPreset::SyncSpin),
        );
    }
}

#[test]
fn progress_indeterminate_spinner_and_animated_icon_auto_tick_and_respect_reduced_motion() {
    let mut rt = AppRuntime::new(BuiltinAnimatedWidgetsApp, Vec2::new(640.0, 480.0));
    let _ = rt.frame(0.0);
    assert!(rt.has_active_animations());

    let _ = rt.tick_with_clock(0.1, 0.1);
    let frame1 = rt.frame(0.0);
    assert!(!matches!(frame1.diff, SceneDiff::Identical));
    assert!(rt.has_active_animations());

    let _ = rt.tick_with_clock(0.1, 0.1);
    let frame2 = rt.frame(0.0);
    assert!(!matches!(frame2.diff, SceneDiff::Identical));
    assert!(rt.has_active_animations());

    rt.set_reduced_motion(true);
    let _ = rt.tick_with_clock(0.1, 0.1);
    let _ = rt.frame(0.0);
    let _ = rt.tick_with_clock(0.1, 0.1);
    let _ = rt.frame(0.0);
    assert!(
        !rt.has_active_animations(),
        "reduced_motion must halt all built-in continuous animations"
    );
}

#[derive(Default)]
struct DiscreteDemandAndCaretApp {
    discrete_after: Option<Duration>,
}

impl Application for DiscreteDemandAndCaretApp {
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
        if let Some(delay) = self.discrete_after {
            view.request_animation_demand(AnimationDemand::After(delay));
        }
        view.text_input(301, TextInputDesc::new(Rect::new(0.0, 0.0, 240.0, 32.0)));
    }
}

#[test]
fn discrete_after_and_caret_blink_do_not_set_continuous_keepalive() {
    let mut rt = AppRuntime::new(
        DiscreteDemandAndCaretApp {
            discrete_after: Some(Duration::from_millis(250)),
        },
        Vec2::new(640.0, 480.0),
    );
    let _ = rt.frame(0.0);
    assert!(
        !rt.has_active_animations(),
        "AnimationDemand::After and CaretBlink must not enable continuous animation keepalive"
    );
    let wake = rt
        .next_wake_in()
        .expect("discrete After demand must schedule a single-shot wake");
    assert!(wake <= Duration::from_millis(250));
}

#[test]
fn frame_pacer_schedules_paced_wake_and_zero_wake_when_suspended() {
    let mut pacer = FramePacer::new(Duration::from_millis(16));
    let t0 = Instant::now();
    pacer.on_present(t0);
    pacer.set_animating(true);

    // 活跃可见态：next_wake 应落在未来节拍点，而非即时忙等。
    let wake = pacer
        .next_wake(t0)
        .expect("active animating pacer must return paced next_wake");
    assert!(wake > t0, "paced wake must sleep until frame interval");

    // 窗口被完全遮挡或最小化（Suspended）时：零唤醒。
    pacer.set_occluded(true);
    assert!(pacer.is_suspended());
    assert!(
        pacer.next_wake(t0).is_none(),
        "suspended pacer must return None for zero wakeups"
    );
}
