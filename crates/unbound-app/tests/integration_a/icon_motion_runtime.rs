//! `#1922` `AppRuntime` 稀疏托管 `IconMotionController` 与 0-FPS 休眠局部重绘集成测试。

use std::time::Duration;

use unbound_anim::{
    CategoryMotionPolicy, CooldownToken, DurationToken, EasingToken, EnterDelayToken,
    IconMotionSlot, IconMotionSpec, IconMotionTier, MotionCategory, MotionPolicy, OneShotPlayback,
    OneShotTrigger, SemanticIconMotion,
};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_gpu::data::TRANSFORM_ANIMATED_BIT;
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::HitRegion;
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::diff::SceneDiff;
use unbound_widgets::{IconDrawCommand, IconMotionBinding, WidgetOutput};

const NODE_A: u64 = 0x1922_0001;
const NODE_B: u64 = 0x1922_0002;
const SUB_TRIGGER_B: u64 = 0x1922_00B1;

#[derive(Clone, Debug)]
struct IconMotionTestState {
    show_a: bool,
    show_b: bool,
    icon_a: FluentIcon,
    slot_a: IconMotionSlot,
    spec_a: IconMotionSpec,
}

struct IconMotionTestApp {
    initial: IconMotionTestState,
}

fn delayed_hover_spec() -> IconMotionSpec {
    IconMotionSpec::one_shot(
        MotionCategory::Decorative,
        OneShotTrigger::HoverEnter,
        OneShotPlayback::PingPong,
        DurationToken::Short,
        EasingToken::FastOutSlowIn,
        EnterDelayToken::Intent,
        CooldownToken::Standard,
    )
}

impl Application for IconMotionTestApp {
    type State = IconMotionTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        self.initial.clone()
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
        if state.show_a {
            let rect_a = Rect::new(40.0, 40.0, 40.0, 40.0);
            let mut out = WidgetOutput {
                hit: Some(HitRegion::new(NODE_A, 0, 10, rect_a)),
                ..WidgetOutput::default()
            };
            out.icons.push(
                IconDrawCommand::new(
                    IconSource::fluent(state.icon_a),
                    Rect::new(48.0, 48.0, 24.0, 24.0),
                    IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(10),
                )
                .with_motion_slot(IconMotionBinding::new(
                    0,
                    state.slot_a,
                    state.spec_a,
                )),
            );
            view.push(NODE_A, out);
        }

        if state.show_b {
            let rect_b = Rect::new(200.0, 40.0, 120.0, 40.0);
            let sub_rect_b = Rect::new(280.0, 44.0, 32.0, 32.0);
            let mut out = WidgetOutput {
                hit: Some(HitRegion::new(NODE_B, 0, 10, rect_b)),
                ..WidgetOutput::default()
            };
            out.sub_hits
                .push(HitRegion::new(SUB_TRIGGER_B, 0, 11, sub_rect_b));
            out.icons.push(
                IconDrawCommand::new(
                    IconSource::fluent(FluentIcon::Home),
                    Rect::new(284.0, 48.0, 24.0, 24.0),
                    IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(11),
                )
                .with_motion_slot(
                    IconMotionBinding::new(
                        0,
                        IconMotionSlot::new(IconMotionTier::M2),
                        delayed_hover_spec(),
                    )
                    .with_trigger_node(SUB_TRIGGER_B),
                ),
            );
            view.push(NODE_B, out);
        }
    }
}

fn default_test_state() -> IconMotionTestState {
    IconMotionTestState {
        show_a: true,
        show_b: true,
        icon_a: FluentIcon::Home,
        slot_a: IconMotionSlot::new(IconMotionTier::M2),
        spec_a: delayed_hover_spec(),
    }
}

#[test]
fn pending_delay_keeps_zero_fps_and_early_leave_cancels_without_repaint() {
    let mut rt = AppRuntime::new(
        IconMotionTestApp {
            initial: default_test_state(),
        },
        Vec2::new(800.0, 600.0),
    );
    let _first = rt.frame(0.0);
    assert!(!rt.has_active_animations());
    assert_eq!(rt.next_wake_in(), None);
    assert_eq!(rt.icon_motions().len(), 2);

    // 悬停进入节点 A，进入 Intent (40ms) PendingDelay 等待期。
    let _ = rt.pointer_move(Vec2::new(56.0, 56.0));
    assert!(
        !rt.has_active_animations(),
        "PendingDelay must keep has_active_animations() == false (strict 0-FPS)"
    );
    let wake = rt
        .next_wake_in()
        .expect("PendingDelay must report discrete next_wake_in()");
    assert!(
        wake <= Duration::from_millis(45),
        "expected discrete wake <= 45ms, got {wake:?}"
    );

    // 消费一次悬停指针进入引发的静止态同步帧，随后在等待期内（t=20ms < 40ms）推进：严格零重绘。
    let _ = rt.frame(0.01);
    assert!(!rt.has_active_animations());
    assert!(rt.next_wake_in().is_some());
    assert!(rt.host_primitives().iter().all(|p| p.transform_idx == 0));

    let mid = rt.frame(0.01);
    assert_eq!(
        mid.diff,
        SceneDiff::Identical,
        "frames during PendingDelay must be zero-repaint Identical"
    );
    assert!(!rt.has_active_animations());
    assert!(rt.next_wake_in().is_some());

    // 在 40ms 到期前划出节点 A：离散定时器立刻取消。
    let _ = rt.pointer_move(Vec2::new(500.0, 500.0));
    assert!(!rt.has_active_animations());
    assert_eq!(rt.next_wake_in(), None);

    // 即使继续推进超过 40ms，也不会被旧定时器唤醒或重绘。
    let _ = rt.frame(0.01);
    let after_leave = rt.frame(0.05);
    assert_eq!(
        after_leave.diff,
        SceneDiff::Identical,
        "early leave during PendingDelay must cancel timer with zero subsequent repaints"
    );
    assert!(rt.host_primitives().iter().all(|p| p.transform_idx == 0));
}

#[test]
fn tier_a_and_tier_b_active_motion_hit_local_damage_and_converge_to_identity_zero_fps() {
    for (label, icon, slot, spec) in [
        (
            "Tier A (Home M2)",
            FluentIcon::Home,
            IconMotionSlot::new(IconMotionTier::M2),
            delayed_hover_spec(),
        ),
        (
            "Tier B (Settings M3 LayeredRig)",
            FluentIcon::Settings,
            IconMotionSlot::new(IconMotionTier::M3),
            SemanticIconMotion::SemanticRig.default_spec(),
        ),
    ] {
        let mut state = default_test_state();
        state.show_b = false;
        state.icon_a = icon;
        state.slot_a = slot;
        state.spec_a = spec;

        let mut rt = AppRuntime::new(
            IconMotionTestApp { initial: state },
            Vec2::new(800.0, 600.0),
        );
        let _first = rt.frame(0.0);
        assert!(
            rt.host_primitives().iter().all(|p| p.transform_idx == 0),
            "{label}: resting frame must output transform_idx == 0"
        );

        let _ = rt.pointer_move(Vec2::new(56.0, 56.0));
        // 越过防抖延迟触发点（Intent=40ms / Micro=24ms）并步进至动画中段。
        let _ = rt.frame(0.045);
        let active_report = rt.frame(0.03);

        assert!(
            rt.has_active_animations(),
            "{label}: active hover motion must report has_active_animations() == true"
        );
        assert!(
            !rt.last_frame_ran_layout(),
            "{label}: icon motion frame must stay on CPU Tier 1 ZeroLayout"
        );
        assert_ne!(
            active_report.diff,
            SceneDiff::Identical,
            "{label}: active motion frame must produce scene diff"
        );
        let damage = active_report.damage_rect.expect(
            "active Tier A/B icon motion must hit local damage_rect, never full-screen None",
        );
        assert!(
            damage.width() < 400 && damage.height() < 400,
            "{label}: expected tight local damage rect, got {damage:?}"
        );
        assert!(
            rt.host_primitives()
                .iter()
                .any(|p| p.transform_idx != 0 && (p.transform_idx & TRANSFORM_ANIMATED_BIT) != 0),
            "{label}: active frame must emit animated GpuTransform with TRANSFORM_ANIMATED_BIT"
        );

        // 持续步进直至自然收敛。
        let mut converged = false;
        for _ in 0..40 {
            let _ = rt.frame(0.016);
            if !rt.has_active_animations() {
                converged = true;
                break;
            }
        }
        assert!(converged, "{label}: OneShot must converge to 0-FPS sleep");
        assert_eq!(rt.next_wake_in(), None);
        assert!(
            rt.host_primitives().iter().all(|p| p.transform_idx == 0),
            "{label}: convergence final frame must reset transform_idx == 0"
        );

        // 收敛后下一帧严格 0-FPS 静止（零重绘）。
        let idle = rt.frame(0.016);
        assert_eq!(idle.diff, SceneDiff::Identical);
    }
}

#[test]
fn window_blur_minimize_hard_suppress_and_unmount_gc_reclaims_slots() {
    let mut rt = AppRuntime::new(
        IconMotionTestApp {
            initial: default_test_state(),
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);
    assert_eq!(rt.icon_motions().len(), 2);

    // 悬停主节点 A 并跨过 40ms 延迟，进入连续播放态。
    let _ = rt.pointer_move(Vec2::new(56.0, 56.0));
    let _ = rt.frame(0.045);
    let _ = rt.frame(0.02);
    assert!(rt.has_active_animations());
    assert_eq!(rt.icon_motions().active_hover_count(), 1);

    // 窗口失焦：立刻广播 HardSuppress，归零且清空定时器。
    let _ = rt.set_window_focused(false);
    assert!(!rt.has_active_animations());
    assert_eq!(rt.next_wake_in(), None);
    assert_eq!(rt.icon_motions().active_hover_count(), 0);
    let _ = rt.frame(0.016);
    assert!(rt.host_primitives().iter().all(|p| p.transform_idx == 0));

    // 重新聚焦并悬停复合控件独立子热区 SUB_TRIGGER_B，进入 PendingDelay 后窗口最小化。
    let _ = rt.set_window_focused(true);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_move(Vec2::new(292.0, 56.0));
    assert!(
        rt.next_wake_in().is_some(),
        "sub-hotspot trigger_node must arm PendingDelay"
    );
    let _ = rt.set_window_minimized(true);
    assert!(!rt.has_active_animations());
    assert_eq!(
        rt.next_wake_in(),
        None,
        "WindowMinimized(true) must clear pending icon motion timers"
    );

    // 卸载两个节点后，帧末纪元 GC 必须立刻回收稀疏表与 LRU 计数归零。
    rt.state_mut().show_a = false;
    rt.state_mut().show_b = false;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.icon_motions().len(),
        0,
        "end-of-frame epoch GC must reclaim unmounted icon motion slots"
    );
    assert_eq!(rt.icon_motions().active_hover_count(), 0);
}

#[test]
fn motion_policy_decorative_and_reduced_motion_take_effect_immediately() {
    let mut rt = AppRuntime::new(
        IconMotionTestApp {
            initial: default_test_state(),
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);

    // 启动 Decorative 悬停动画（Intent=40ms 延迟，Short=167ms 播放）。
    let _ = rt.pointer_move(Vec2::new(56.0, 56.0));
    let _ = rt.frame(0.045);
    let _ = rt.frame(0.02);
    assert!(rt.has_active_animations());

    // 实时关闭 Decorative 分类开关：下一帧立即收敛归零并停止连续唤醒。
    let mut cats = [CategoryMotionPolicy::normal(); 5];
    cats[MotionCategory::Decorative.index()] = CategoryMotionPolicy::new(false, 1.0);
    let no_decorative = MotionPolicy::with_categories(true, false, 1.0, cats);
    rt.context_mut().set_motion_policy(no_decorative);
    let _ = rt.frame(0.016);
    assert!(
        !rt.has_active_animations(),
        "disabling MotionCategory::Decorative must immediately stop decorative icon hover motion"
    );
    assert!(rt.host_primitives().iter().all(|p| p.transform_idx == 0));

    // 切换至 reduced_motion：再次悬停独立子热区 B 不得进入播放态。
    rt.context_mut().set_motion_policy(MotionPolicy::reduced());
    let _ = rt.pointer_move(Vec2::new(292.0, 56.0));
    let _ = rt.frame(0.05);
    assert!(!rt.has_active_animations());
    assert_eq!(rt.next_wake_in(), None);
}

#[test]
fn animated_icon_active_loop_advances_and_pauses_on_minimize_and_disabled() {
    use unbound_icons::AnimatedIconPreset;
    use unbound_widgets::{AnimatedIconDesc, ControlState, emit_animated_icon};

    const SPINNER_NODE: u64 = 0x1922_00A0;

    #[derive(Clone, Debug)]
    struct SpinnerState {
        disabled: bool,
    }

    struct SpinnerApp {
        disabled: bool,
    }

    impl Application for SpinnerApp {
        type State = SpinnerState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            SpinnerState {
                disabled: self.disabled,
            }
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
            let desc = AnimatedIconDesc::new(Rect::new(24.0, 24.0, 24.0, 24.0))
                .with_preset(AnimatedIconPreset::Spinner)
                .with_z(10.0);
            let control = ControlState {
                disabled: state.disabled,
                ..ControlState::default()
            };
            view.push(
                SPINNER_NODE,
                emit_animated_icon(SPINNER_NODE, &desc, control),
            );
        }
    }

    let mut rt = AppRuntime::new(SpinnerApp { disabled: false }, Vec2::new(400.0, 300.0));
    let _first = rt.frame(0.0);
    assert!(
        rt.has_active_animations(),
        "M4 ActiveStateLoop Spinner must start animating on first frame"
    );
    assert!(rt.icon_motions().has_continuous_animations());

    // Advance multiple frames: progress must advance continuously (not overwritten to 0.0).
    let payloads_0 = rt.scene().payloads.clone();
    let f1 = rt.frame(0.05);
    let payloads_1 = rt.scene().payloads.clone();
    assert_ne!(
        payloads_1, payloads_0,
        "ActiveStateLoop Spinner must advance arc payload across frames"
    );
    assert!(
        f1.damage_rect
            .is_some_and(|d| d.width() > 0 && d.height() > 0),
        "ActiveStateLoop Spinner must produce non-empty local damage rect"
    );
    let f2 = rt.frame(0.05);
    let payloads_2 = rt.scene().payloads.clone();
    assert_ne!(
        payloads_2, payloads_1,
        "ActiveStateLoop Spinner must keep advancing continuously"
    );
    assert!(
        f2.damage_rect
            .is_some_and(|d| d.width() > 0 && d.height() > 0),
        "ActiveStateLoop Spinner must continue producing local damage rect"
    );
    assert!(rt.has_active_animations());

    // WindowMinimized(true) must pause the active loop cleanly.
    let _ = rt.set_window_minimized(true);
    assert!(
        !rt.has_active_animations(),
        "WindowMinimized(true) must pause M4 ActiveStateLoop"
    );
    assert!(!rt.icon_motions().has_continuous_animations());

    // Disabled AnimatedIcon must stay at M0 silent without continuous animations.
    let mut rt_disabled = AppRuntime::new(SpinnerApp { disabled: true }, Vec2::new(400.0, 300.0));
    let _ = rt_disabled.frame(0.0);
    assert!(
        !rt_disabled.has_active_animations(),
        "disabled AnimatedIcon must stay paused at M0"
    );
}

#[test]
fn all_nine_icon_motion_profiles_evaluate_differentiated_curves_hit_local_damage_and_converge() {
    use unbound_anim::{
        FlipAxis, IconMotionOverride, IconMotionProfile, NudgeDirection, RotationDirection,
    };

    let profiles = [
        ("Lift", IconMotionProfile::Lift, OneShotPlayback::PingPong),
        (
            "Bounce",
            IconMotionProfile::Bounce,
            OneShotPlayback::PingPong,
        ),
        (
            "Spin",
            IconMotionProfile::Spin {
                direction: RotationDirection::Clockwise,
            },
            OneShotPlayback::PlayOnce,
        ),
        (
            "HalfTurn",
            IconMotionProfile::HalfTurn {
                direction: RotationDirection::CounterClockwise,
            },
            OneShotPlayback::PlayOnce,
        ),
        (
            "QuarterTurn",
            IconMotionProfile::QuarterTurn {
                direction: RotationDirection::Clockwise,
            },
            OneShotPlayback::PlayOnce,
        ),
        (
            "Wiggle",
            IconMotionProfile::Wiggle,
            OneShotPlayback::PingPong,
        ),
        (
            "Nudge",
            IconMotionProfile::Nudge {
                direction: NudgeDirection::Right,
            },
            OneShotPlayback::PingPong,
        ),
        (
            "Flip",
            IconMotionProfile::Flip {
                axis: FlipAxis::Horizontal,
            },
            OneShotPlayback::PingPong,
        ),
        (
            "PulseScale",
            IconMotionProfile::PulseScale,
            OneShotPlayback::PingPong,
        ),
    ];

    struct ProfileApp {
        profile: IconMotionProfile,
        playback: OneShotPlayback,
    }
    impl Application for ProfileApp {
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
            let rect = Rect::new(40.0, 40.0, 40.0, 40.0);
            let mut out = WidgetOutput {
                hit: Some(HitRegion::new(NODE_A, 0, 10, rect)),
                ..WidgetOutput::default()
            };
            let spec = IconMotionSpec::one_shot(
                MotionCategory::Decorative,
                OneShotTrigger::HoverEnter,
                self.playback,
                DurationToken::Short,
                EasingToken::FastOutSlowIn,
                EnterDelayToken::Micro,
                CooldownToken::Standard,
            );
            out.icons.push(
                IconDrawCommand::new(
                    IconSource::fluent(FluentIcon::Home),
                    Rect::new(48.0, 48.0, 24.0, 24.0),
                    IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(10),
                )
                .with_motion_slot(
                    IconMotionBinding::new(0, IconMotionSlot::new(IconMotionTier::M3), spec)
                        .with_override(IconMotionOverride::Profile(self.profile)),
                ),
            );
            view.push(NODE_A, out);
        }
    }

    let mut active_transforms: Vec<unbound_gpu::data::GpuTransform> = Vec::new();
    for (label, profile, playback) in profiles {
        let mut rt = AppRuntime::new(ProfileApp { profile, playback }, Vec2::new(800.0, 600.0));
        let _ = rt.frame(0.0);
        assert!(rt.host_primitives().iter().all(|p| p.transform_idx == 0));

        let _ = rt.pointer_move(Vec2::new(56.0, 56.0));
        let _ = rt.frame(0.03);
        let active = rt.frame(0.04);
        assert!(
            rt.has_active_animations(),
            "{label}: must be actively animating"
        );
        let damage = active
            .damage_rect
            .expect("active profile motion must hit local damage_rect");
        assert!(
            damage.width() < 400 && damage.height() < 400,
            "{label}: expected tight local damage rect, got {damage:?}"
        );
        let anim_prim = rt
            .host_primitives()
            .iter()
            .find(|p| p.transform_idx != 0 && (p.transform_idx & TRANSFORM_ANIMATED_BIT) != 0)
            .unwrap_or_else(|| panic!("{label}: must emit animated GpuTransform"));
        let idx = (anim_prim.transform_idx & unbound_gpu::data::TRANSFORM_INDEX_MASK) as usize;
        active_transforms.push(rt.scene().transforms[idx]);

        // 自然收敛至 0-FPS 且 transform_idx 归零。
        let mut converged = false;
        for _ in 0..40 {
            let _ = rt.frame(0.016);
            if !rt.has_active_animations() {
                converged = true;
                break;
            }
        }
        assert!(converged, "{label}: must converge to 0-FPS");
        assert!(
            rt.host_primitives().iter().all(|p| p.transform_idx == 0),
            "{label}: converged frame must reset transform_idx == 0"
        );
    }

    // 确认不同曲线确实生成了差异化仿射矩阵（而非全部退化为同一种曲线）。
    let lift_mat = active_transforms[0];
    let spin_mat = active_transforms[2];
    let nudge_mat = active_transforms[6];
    let flip_mat = active_transforms[7];
    assert_ne!(lift_mat.linear, spin_mat.linear);
    assert_ne!(lift_mat.translation, nudge_mat.translation);
    assert_ne!(lift_mat.linear, flip_mat.linear);
}

#[test]
fn custom_rig_duotone_and_hover_spin_buttons_hit_local_damage_and_clamp_per_layer() {
    use unbound_icons::{
        CustomIconRig, CustomIconRigLayer, DuotonePreset, IconLayerColor, PathIconSource,
        RIG_VIEW_BOX_20, RigKeyframe, RigLayerMotion,
    };
    use unbound_widgets::ControlState;
    use unbound_widgets::shell::{IconButtonDesc, WidgetIcon, emit_icon_button};

    const BTN_RIG: u64 = 0x1964_0001;
    const BTN_DUOTONE: u64 = 0x1964_0002;
    const BTN_REFRESH: u64 = 0x1964_0003;

    struct HoverButtonsApp {
        rig: CustomIconRig,
    }

    impl Application for HoverButtonsApp {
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
            let idle = ControlState::default();
            let rig_desc = IconButtonDesc::new(WidgetIcon::custom_rig(self.rig.clone()), "Custom")
                .with_rect(Rect::new(20.0, 20.0, 36.0, 36.0));
            view.push(BTN_RIG, emit_icon_button(BTN_RIG, &rig_desc, idle));

            let duotone_desc =
                IconButtonDesc::new(WidgetIcon::duotone_source(DuotonePreset::Delete), "Delete")
                    .with_rect(Rect::new(100.0, 20.0, 36.0, 36.0));
            view.push(
                BTN_DUOTONE,
                emit_icon_button(BTN_DUOTONE, &duotone_desc, idle),
            );

            let refresh_desc = IconButtonDesc::new(FluentIcon::Refresh, "Refresh")
                .with_rect(Rect::new(180.0, 20.0, 36.0, 36.0));
            view.push(
                BTN_REFRESH,
                emit_icon_button(BTN_REFRESH, &refresh_desc, idle),
            );
        }
    }

    // 故意填入超限 90 度旋转（非 FullSpin）+ opacity_mul=0.5，验证逐层 max_tier 硬钳制。
    let rig = CustomIconRig::builder()
        .with_layer(
            CustomIconRigLayer::from_path(
                PathIconSource::new("M4 10H16", RIG_VIEW_BOX_20).with_stroke(1.5),
            )
            .with_color(IconLayerColor::Foreground)
            .with_motion(
                RigLayerMotion::new().with_keyframe(
                    RigKeyframe::at(0.5)
                        .with_rotation_deg(90.0)
                        .with_opacity_mul(0.5),
                ),
            ),
        )
        .with_layer(
            CustomIconRigLayer::from_path(
                PathIconSource::new("M10 4V16", RIG_VIEW_BOX_20).with_stroke(1.5),
            )
            .with_color(IconLayerColor::Accent),
        );

    let mut rt = AppRuntime::new(HoverButtonsApp { rig }, Vec2::new(600.0, 300.0));
    let _ = rt.frame(0.0);
    assert!(rt.host_primitives().iter().all(|p| p.transform_idx == 0));

    // 1. 悬停 CustomIconRig 按钮：局部脏区命中，逐层旋转被钳制在 M3 25° 内，且收敛归零。
    let _ = rt.pointer_move(Vec2::new(38.0, 38.0));
    let _ = rt.frame(0.03);
    let rig_active = rt.frame(0.08);
    assert!(rt.has_active_animations());
    let rig_dmg = rig_active
        .damage_rect
        .expect("CustomIconRig hover must hit local damage_rect");
    assert!(rig_dmg.width() < 200 && rig_dmg.height() < 200);
    let anim_prim = rt
        .host_primitives()
        .iter()
        .find(|p| p.transform_idx != 0 && (p.transform_idx & TRANSFORM_ANIMATED_BIT) != 0)
        .expect("CustomIconRig must emit animated layer transform");
    let idx = (anim_prim.transform_idx & unbound_gpu::data::TRANSFORM_INDEX_MASK) as usize;
    let rot_rad = rt.scene().transforms[idx].linear[1].atan2(rt.scene().transforms[idx].linear[0]);
    assert!(
        rot_rad.to_degrees().abs() <= 25.5,
        "non-exempt CustomIconRig layer rotation must be clamped by M3 <= 25 deg, got {}",
        rot_rad.to_degrees()
    );
    for _ in 0..40 {
        let _ = rt.frame(0.016);
        if !rt.has_active_animations() {
            break;
        }
    }
    assert!(!rt.has_active_animations());
    assert!(rt.host_primitives().iter().all(|p| p.transform_idx == 0));

    // 2. 悬停 DuotonePreset::Delete 按钮：触发 Tier B 拆层动效且命中局部脏区，结束后归零。
    let _ = rt.pointer_move(Vec2::new(118.0, 38.0));
    let _ = rt.frame(0.03);
    let dt_active = rt.frame(0.05);
    assert!(rt.has_active_animations());
    let dt_dmg = dt_active
        .damage_rect
        .expect("DuotonePreset::Delete hover must hit local damage_rect");
    assert!(dt_dmg.width() < 200 && dt_dmg.height() < 200);
    for _ in 0..40 {
        let _ = rt.frame(0.016);
        if !rt.has_active_animations() {
            break;
        }
    }
    assert!(!rt.has_active_animations());
    assert!(rt.host_primitives().iter().all(|p| p.transform_idx == 0));

    // 3. 悬停 Refresh 按钮：放行单次旋转（非 M4 持续循环），收敛后归零 0-FPS。
    let _ = rt.pointer_move(Vec2::new(198.0, 38.0));
    let _ = rt.frame(0.03);
    let rf_active = rt.frame(0.05);
    assert!(rt.has_active_animations());
    let rf_dmg = rf_active
        .damage_rect
        .expect("Refresh hover spin must hit local damage_rect");
    assert!(rf_dmg.width() < 200 && rf_dmg.height() < 200);
    for _ in 0..50 {
        let _ = rt.frame(0.016);
        if !rt.has_active_animations() {
            break;
        }
    }
    assert!(
        !rt.has_active_animations() && !rt.icon_motions().has_continuous_animations(),
        "Refresh hover single-shot spin must converge to 0-FPS, never M4 continuous loop"
    );
    assert!(rt.host_primitives().iter().all(|p| p.transform_idx == 0));
}

#[test]
fn default_motion_profile_routes_differentiated_motions_under_default_override() {
    use unbound_icons::DuotonePreset;
    use unbound_widgets::ControlState;
    use unbound_widgets::shell::{IconButtonDesc, WidgetIcon, emit_icon_button};

    struct DefaultRouteApp {
        icon: WidgetIcon,
    }

    impl Application for DefaultRouteApp {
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
            // 严格使用 IconMotionOverride::Default，验证 shell.rs 与 IconMotionController 默认路由接线。
            let desc = IconButtonDesc::new(self.icon.clone(), "Action")
                .with_rect(Rect::new(40.0, 40.0, 36.0, 36.0));
            view.push(
                NODE_A,
                emit_icon_button(NODE_A, &desc, ControlState::default()),
            );
        }
    }

    let cases: [(&str, WidgetIcon); 6] = [
        (
            "MoreHorizontal (Lift)",
            WidgetIcon::from(FluentIcon::MoreHorizontal),
        ),
        (
            "RotateCcw (Spin CCW)",
            WidgetIcon::from(FluentIcon::RotateCcw),
        ),
        ("Undo (QuarterTurn CCW)", WidgetIcon::from(FluentIcon::Undo)),
        (
            "ArrowLeft (Nudge Left)",
            WidgetIcon::from(FluentIcon::ArrowLeft),
        ),
        (
            "FlipHorizontal (Flip H)",
            WidgetIcon::from(FluentIcon::FlipHorizontal),
        ),
        (
            "DuotoneRefresh (Spin CW)",
            WidgetIcon::duotone_source(DuotonePreset::Refresh),
        ),
    ];

    let mut samples: Vec<(&str, unbound_gpu::data::GpuTransform)> = Vec::new();
    for (label, icon) in cases {
        let mut rt = AppRuntime::new(DefaultRouteApp { icon }, Vec2::new(400.0, 300.0));
        let _ = rt.frame(0.0);
        assert!(rt.host_primitives().iter().all(|p| p.transform_idx == 0));

        let _ = rt.pointer_move(Vec2::new(58.0, 58.0));
        let _ = rt.frame(0.03);
        let active = rt.frame(0.06);
        assert!(
            rt.has_active_animations(),
            "{label}: default override must animate on hover"
        );
        let dmg = active
            .damage_rect
            .unwrap_or_else(|| panic!("{label}: must hit local damage_rect"));
        assert!(
            dmg.width() < 200 && dmg.height() < 200,
            "{label}: expected local damage rect, got {dmg:?}"
        );
        let anim_prim = rt
            .host_primitives()
            .iter()
            .find(|p| p.transform_idx != 0 && (p.transform_idx & TRANSFORM_ANIMATED_BIT) != 0)
            .unwrap_or_else(|| panic!("{label}: must emit animated GpuTransform"));
        let idx = (anim_prim.transform_idx & unbound_gpu::data::TRANSFORM_INDEX_MASK) as usize;
        samples.push((label, rt.scene().transforms[idx]));

        let mut converged = false;
        for _ in 0..50 {
            let _ = rt.frame(0.016);
            if !rt.has_active_animations() {
                converged = true;
                break;
            }
        }
        assert!(converged, "{label}: must converge to 0-FPS");
        assert!(
            rt.host_primitives().iter().all(|p| p.transform_idx == 0),
            "{label}: converged frame must reset transform_idx == 0"
        );
    }

    let home = samples[0].1;
    let rotate_ccw = samples[1].1;
    let undo = samples[2].1;
    let arrow_left = samples[3].1;
    let flip_h = samples[4].1;
    let duotone_refresh = samples[5].1;

    // 1. RotateCcw 为逆时针全旋（rot < 0 且放行突破 25°）；DuotonePreset::Refresh 为顺时针全旋（rot > 0）。
    let ccw_deg = rotate_ccw.linear[1]
        .atan2(rotate_ccw.linear[0])
        .to_degrees();
    let refresh_deg = duotone_refresh.linear[1]
        .atan2(duotone_refresh.linear[0])
        .to_degrees();
    let undo_deg = undo.linear[1].atan2(undo.linear[0]).to_degrees();
    assert!(
        ccw_deg < -1.0,
        "RotateCcw under Default override must rotate counter-clockwise, got {ccw_deg} deg"
    );
    assert!(
        refresh_deg > 1.0,
        "DuotonePreset::Refresh under Default override must rotate clockwise, got {refresh_deg} deg"
    );
    assert!(
        undo_deg < -1.0,
        "Undo under Default override must execute QuarterTurn CCW, got {undo_deg} deg"
    );

    // 2. ArrowLeft 为左向轻推（零旋转、负 X 位移），与 Home 上浮明显区分。
    let arrow_deg = arrow_left.linear[1]
        .atan2(arrow_left.linear[0])
        .to_degrees();
    assert!(
        arrow_deg.abs() < 1e-3 && arrow_left.translation[0] < -0.1,
        "ArrowLeft under Default override must nudge left, got deg={arrow_deg}, tx={}",
        arrow_left.translation[0]
    );
    assert_ne!(home.translation, arrow_left.translation);

    // 3. FlipHorizontal 为水平缩放翻转（scale_x < 1.0, scale_y ≈ 1.0），不再退化为 Lift。
    assert!(
        flip_h.linear[0] < 0.995 && (flip_h.linear[3] - 1.0).abs() < 1e-3,
        "FlipHorizontal under Default override must shrink X scale, got linear={:?}",
        flip_h.linear
    );
    assert_ne!(home.linear, flip_h.linear);
}
