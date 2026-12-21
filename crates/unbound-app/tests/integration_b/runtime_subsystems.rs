//! P1 运行时子系统行为测试：局部状态池及其生命周期钩子、定时器、
//! 跨线程结果、快捷键映射以及滚轮 / 右键菜单路径。
//!

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, AppWaker, Application, DirtyFlags, EventOutcome,
    LifecycleEvent, Modifiers, ViewBuilder,
};
use unbound_input::{HitRegion, PointerButton};
use unbound_math::{Rect, Vec2};
use unbound_widgets::WidgetOutput;

const INNER: u64 = 10;
const OUTER: u64 = 11;
const STATE_KEY: u64 = 12;

#[derive(Default)]
struct Probe {
    render_state: bool,
    mounted: Vec<u64>,
    unmounted: Vec<u64>,
    focused: Vec<u64>,
    blurred: Vec<u64>,
    timer_hits: u32,
    async_hits: u32,
    shortcuts: Vec<String>,
    wheel: Vec<(Option<u64>, Vec2)>,
    menus: Vec<u64>,
    clicks: u32,
}

#[derive(Debug, Default)]
struct Counter {
    frames: u32,
}

struct SubsystemApp {
    probe: Probe,
}

impl Application for SubsystemApp {
    type State = Probe;

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        // `init` 中调度的定时器也必须正常触发，不可被丢弃。
        ctx.set_timeout(Duration::from_millis(100), |token| AppEvent::Timer {
            token,
        });
        std::mem::take(&mut self.probe)
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        let dirty = match event {
            AppEvent::Tick { .. } => {
                if state.render_state {
                    DirtyFlags::PAINT
                } else {
                    DirtyFlags::NONE
                }
            }
            AppEvent::Timer { .. } => {
                state.timer_hits += 1;
                DirtyFlags::PAINT
            }
            AppEvent::Text { .. } => {
                state.async_hits += 1;
                DirtyFlags::PAINT
            }
            AppEvent::Command { id, .. } => {
                state.shortcuts.push(id.as_str().to_owned());
                DirtyFlags::PAINT
            }
            AppEvent::Wheel { target, delta, .. } => {
                state.wheel.push((target, delta));
                ctx.consume_scroll(Vec2::new(2.0, 0.0));
                DirtyFlags::NONE
            }
            AppEvent::Click { .. } => {
                state.clicks += 1;
                DirtyFlags::PAINT
            }
            AppEvent::ContextMenu { node, .. } => {
                state.menus.push(node);
                DirtyFlags::PAINT
            }
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn lifecycle(&mut self, _state: &mut Self::State, event: LifecycleEvent) -> DirtyFlags {
        match event {
            LifecycleEvent::Mounted(key) => _state.mounted.push(key),
            LifecycleEvent::Unmounted(key) => _state.unmounted.push(key),
            LifecycleEvent::Focused(key) => _state.focused.push(key),
            LifecycleEvent::Blurred(key) => _state.blurred.push(key),
        }
        DirtyFlags::NONE
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        if state.render_state {
            view.use_state::<Counter>(STATE_KEY).frames += 1;
        }

        let outer = WidgetOutput {
            hit: Some(HitRegion::new(
                OUTER,
                unbound_input::HitLayer::Flow,
                0,
                Rect::new(0.0, 0.0, 400.0, 300.0),
            )),
            ..WidgetOutput::default()
        };
        view.push(OUTER, outer);

        let inner = WidgetOutput {
            hit: Some(HitRegion::new(
                INNER,
                unbound_input::HitLayer::Flow,
                10,
                Rect::new(20.0, 20.0, 100.0, 100.0),
            )),
            ..WidgetOutput::default()
        };
        view.push(INNER, inner);
    }
}

fn runtime() -> AppRuntime<SubsystemApp> {
    AppRuntime::new(
        SubsystemApp {
            probe: Probe::default(),
        },
        Vec2::new(400.0, 300.0),
    )
}

#[test]
fn a_state_key_is_mounted_and_unmounted_with_its_lifecycle_hooks() {
    let mut runtime = runtime();
    runtime.frame(0.0);
    assert!(runtime.state().mounted.is_empty());

    runtime.state_mut().render_state = true;
    runtime.invalidate();
    runtime.frame(0.0);
    assert_eq!(runtime.state().mounted, vec![STATE_KEY]);
    assert_eq!(
        runtime.with_state::<Counter, _>(STATE_KEY, |state| state.frames),
        1
    );

    let probe = runtime.state_mut();
    probe.render_state = false;
    runtime.invalidate();
    runtime.frame(0.0);
    assert_eq!(runtime.state().unmounted, vec![STATE_KEY]);
    assert!(
        runtime.state_store().is_empty(),
        "unmounted state is reclaimed"
    );
}

#[test]
fn a_timeout_scheduled_in_init_fires_on_the_first_frame_past_its_deadline() {
    let mut runtime = runtime();
    runtime.frame(0.05);
    assert_eq!(runtime.state().timer_hits, 0);
    runtime.frame(0.10);
    assert_eq!(runtime.state().timer_hits, 1, "the timeout fired once");
    runtime.frame(0.50);
    assert_eq!(runtime.state().timer_hits, 1, "a timeout is one-shot");
}

#[test]
fn a_background_task_is_reduced_without_polling_the_loop_by_hand() {
    #[derive(Debug)]
    struct CountingWaker(Arc<AtomicUsize>);

    impl AppWaker for CountingWaker {
        fn wake(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let woke = Arc::new(AtomicUsize::new(0));
    let mut runtime = runtime();
    runtime.set_waker(Arc::new(CountingWaker(Arc::clone(&woke))));
    let context = runtime.context();
    context.spawn(|| AppEvent::Text {
        text: "ready".to_owned(),
    });

    for _ in 0..200 {
        runtime.frame(0.016);
        // `AppContext::spawn` 先向通道投递事件再调用 `waker.wake()`，
        // 主线程可能在后台线程执行 `wake()` 之前就先消费掉事件，需同时等待两者完成。
        if runtime.state().async_hits == 1 && woke.load(Ordering::SeqCst) >= 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(runtime.state().async_hits, 1);
    assert!(woke.load(Ordering::SeqCst) >= 1, "the waker was signalled");
}

#[test]
fn a_two_chord_sequence_fires_a_shortcut_and_plain_keys_still_reduce() {
    let mut runtime = runtime();
    let seq = unbound_input::InputSequence::from_chords(vec![
        unbound_input::InputChord::character('k').with_ctrl(),
        unbound_input::InputChord::character('s').with_ctrl(),
    ]);
    runtime.register_command(
        unbound_input::CommandMeta::new("test.save_chord", "Save Chord", "Test")
            .with_default_binding(unbound_input::DefaultBinding::new(
                seq,
                unbound_input::TriggerPhase::Press,
            )),
    );

    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    runtime.key(AppKey::Character('k'), true, ctrl);
    assert!(runtime.state().shortcuts.is_empty());
    runtime.key(AppKey::Character('s'), true, ctrl);
    assert_eq!(
        runtime.state().shortcuts,
        vec!["test.save_chord".to_owned()]
    );
}

#[test]
fn the_wheel_delta_bubbles_the_unconsumed_remainder_to_the_outer_region() {
    let mut runtime = runtime();
    runtime.frame(0.0);

    runtime.wheel(Vec2::new(50.0, 50.0), Vec2::new(10.0, 0.0));
    let wheel = &runtime.state().wheel;
    assert_eq!(wheel.len(), 2, "inner then outer");
    assert_eq!(wheel[0], (Some(INNER), Vec2::new(10.0, 0.0)));
    assert_eq!(wheel[1], (Some(OUTER), Vec2::new(8.0, 0.0)));
}

#[test]
fn a_secondary_click_reports_a_context_menu_request() {
    let mut runtime = runtime();
    runtime.frame(0.0);

    runtime.pointer_move(Vec2::new(50.0, 50.0));
    runtime.pointer_down(Vec2::new(50.0, 50.0), PointerButton::Right);
    runtime.pointer_up(Vec2::new(50.0, 50.0), PointerButton::Right);
    assert_eq!(
        runtime.state().clicks,
        0,
        "a right click is not an activation"
    );
    assert_eq!(runtime.state().menus, vec![INNER]);
}

#[test]
fn a_skipped_frame_does_not_unmount_anything() {
    let mut runtime = runtime();
    runtime.state_mut().render_state = true;
    runtime.invalidate();
    runtime.frame(0.0);
    assert_eq!(runtime.state().mounted, vec![STATE_KEY]);

    // 未发生任何变更，因此视图不重建且该键保持挂载。
    runtime.frame(0.0);
    assert!(runtime.state().unmounted.is_empty());
}

#[test]
fn runtime_text_render_backend_switching_and_invalidation() {
    let mut runtime = runtime();
    runtime.frame(0.0);

    let mut settings = runtime.text_settings().clone();
    settings.raster_backend = unbound_text::RasterBackend::Cosmic;
    let tier = runtime.apply_text_settings(&settings);
    let cosmic_available = unbound_text::TextCapabilities::probe()
        .backend_status(unbound_text::RasterBackend::Cosmic)
        .is_available();

    if cosmic_available {
        // Windows 默认后端为 DirectWrite，切换至 Cosmic 触发位图级失效；
        // 非 Windows 默认后端本就是 Cosmic，重复应用无变更，改切相位档位验证位图级失效。
        #[cfg(windows)]
        {
            assert_eq!(tier, unbound_text::InvalidationTier::Bitmap);
            assert!(runtime.dirty().contains(unbound_app::DirtyFlags::ALL));
        }
        #[cfg(not(windows))]
        {
            assert_eq!(tier, unbound_text::InvalidationTier::None);
            settings.phase_mode = unbound_text::PhaseMode::One;
            let phase_tier = runtime.apply_text_settings(&settings);
            assert_eq!(phase_tier, unbound_text::InvalidationTier::Bitmap);
            assert!(runtime.dirty().contains(unbound_app::DirtyFlags::ALL));
        }

        let report = runtime.text_render_report();
        assert_eq!(report.backend, unbound_text::RasterBackend::Cosmic);
        assert_eq!(
            runtime.text_settings().raster_backend,
            unbound_text::RasterBackend::Cosmic
        );
    } else {
        // 未编入 backend-swash（如 Windows 默认单 crate 构建）时，请求 Cosmic 应回退维持
        // DirectWrite 且 settings 与 report 保持单源一致，再切相位档位验证位图级失效。
        assert_eq!(tier, unbound_text::InvalidationTier::Bitmap);
        let report = runtime.text_render_report();
        assert_eq!(report.backend, unbound_text::RasterBackend::DirectWrite);
        assert!(report.fallback_count > 0);
        assert_eq!(
            runtime.text_settings().raster_backend,
            unbound_text::RasterBackend::DirectWrite
        );

        let mut phase_settings = runtime.text_settings().clone();
        phase_settings.phase_mode = unbound_text::PhaseMode::One;
        let phase_tier = runtime.apply_text_settings(&phase_settings);
        assert_eq!(phase_tier, unbound_text::InvalidationTier::Bitmap);
        assert!(runtime.dirty().contains(unbound_app::DirtyFlags::ALL));
    }
}

#[test]
fn app_context_and_runtime_apply_motion_settings_single_loop() {
    let mut settings = unbound_theme::MotionSettings {
        reduced_motion: unbound_theme::ReducedMotionMode::AlwaysOff,
        ..Default::default()
    };
    settings.categories.scrolling.enabled = false;
    settings.categories.surface_fade.speed_scale = Some(2.0);

    let mut ctx = AppContext::new(Vec2::new(400.0, 300.0));
    ctx.apply_motion_settings(&settings);
    assert!(
        ctx.motion_policy
            .should_snap_for(unbound_anim::MotionCategory::Scrolling, false)
    );
    assert!(
        !ctx.motion_policy
            .should_snap_for(unbound_anim::MotionCategory::Movement, false)
    );
    assert!(
        (ctx.motion_policy
            .effective_speed_for(unbound_anim::MotionCategory::SurfaceFade)
            - 2.0)
            .abs()
            < 1e-6
    );
    assert!(
        (ctx.motion_policy
            .effective_speed_for(unbound_anim::MotionCategory::Decorative)
            - 1.0)
            .abs()
            < 1e-6
    );

    let mut rt = runtime();
    rt.frame(0.0);
    rt.apply_motion_settings(&settings);
    assert!(
        rt.context()
            .motion_policy
            .should_snap_for(unbound_anim::MotionCategory::Scrolling, false)
    );
    assert!(rt.dirty().contains(DirtyFlags::PAINT));
}

#[test]
fn set_motion_speed_scale_updates_all_categories_and_decorative_shared_phase() {
    let mut ctx = AppContext::new(Vec2::new(400.0, 300.0));
    ctx.set_motion_speed_scale(1.5);
    for cat in unbound_anim::MotionCategory::ALL {
        assert!(
            (ctx.motion_policy.effective_speed_for(cat) - 1.5).abs() < 1e-6,
            "category {cat:?} should reflect updated speed scale"
        );
    }

    // 仅关闭 Decorative 时，共享 shimmer/spinner 相位停止推进；独立调速 2.0x 时按分类倍速推进。
    let mut rt = runtime();
    let base_shimmer = rt.shimmer_phase();
    let base_spinner = rt.spinner_phase();

    let mut dec_off = unbound_theme::MotionSettings {
        reduced_motion: unbound_theme::ReducedMotionMode::AlwaysOff,
        ..Default::default()
    };
    dec_off.categories.decorative.enabled = false;
    rt.apply_motion_settings(&dec_off);
    rt.advance(0.1);
    assert!((rt.shimmer_phase() - base_shimmer).abs() < 1e-6);
    assert!((rt.spinner_phase() - base_spinner).abs() < 1e-6);

    let mut dec_fast = unbound_theme::MotionSettings {
        reduced_motion: unbound_theme::ReducedMotionMode::AlwaysOff,
        ..Default::default()
    };
    dec_fast.categories.decorative.speed_scale = Some(2.0);
    rt.apply_motion_settings(&dec_fast);
    rt.advance(0.1);
    let fast_shimmer_delta = rt.shimmer_phase() - base_shimmer;
    let fast_spinner_delta = rt.spinner_phase() - base_spinner;

    let mut rt_normal = runtime();
    let normal_base_shimmer = rt_normal.shimmer_phase();
    let normal_base_spinner = rt_normal.spinner_phase();
    let dec_normal = unbound_theme::MotionSettings {
        reduced_motion: unbound_theme::ReducedMotionMode::AlwaysOff,
        ..Default::default()
    };
    rt_normal.apply_motion_settings(&dec_normal);
    rt_normal.advance(0.1);
    let normal_shimmer_delta = rt_normal.shimmer_phase() - normal_base_shimmer;
    let normal_spinner_delta = rt_normal.spinner_phase() - normal_base_spinner;

    assert!((fast_shimmer_delta - 2.0 * normal_shimmer_delta).abs() < 1e-5);
    assert!((fast_spinner_delta - 2.0 * normal_spinner_delta).abs() < 1e-5);
}

#[test]
fn scrolling_category_replaces_smooth_scrolling_in_app_context_and_scroll_state() {
    let mut settings = unbound_theme::MotionSettings {
        reduced_motion: unbound_theme::ReducedMotionMode::AlwaysOff,
        ..Default::default()
    };
    settings.categories.scrolling.enabled = false;

    let mut ctx = AppContext::new(Vec2::new(400.0, 300.0));
    ctx.apply_motion_settings(&settings);

    // 关闭 Scrolling 时，ScrollState 立即瞬切至目标位置。
    let desc = unbound_widgets::ScrollViewDesc::new(
        unbound_math::Rect::new(0.0, 0.0, 200.0, 200.0),
        Vec2::new(200.0, 1000.0),
    );
    let mut scroll = unbound_widgets::ScrollState::new();
    scroll.scroll_to(&desc, Vec2::new(0.0, 320.0));
    let _ = scroll.step_with_policy(&desc, 0.016, ctx.motion_policy);
    assert!(
        (scroll.offset().y - 320.0).abs() < 1e-4,
        "scrolling disabled should snap immediately"
    );

    // 同策略下 Movement 与 SurfaceFade 仍保持平滑动画。
    let mut pane = unbound_anim::CollapsiblePaneAnimator::settled(0.0);
    pane.expand();
    let _ = pane.step(0.016, ctx.motion_policy);
    assert!(pane.is_animating(), "movement should still animate");

    let mut osd = unbound_app::scale_osd::ManagedScaleOsd::new();
    osd.trigger_show(1.5, ctx.motion_policy);
    let _ = osd.tick(0.02, ctx.motion_policy);
    assert!(osd.needs_animation(), "surface fade should still animate");
}

#[test]
fn runtime_subsystems_four_category_isolation() {
    use unbound_anim::{CollapsiblePaneAnimator, MotionCategory};
    use unbound_app::prelude::{IdleAutoHideConfig, IdleAutoHideController};
    use unbound_app::scale_osd::ManagedScaleOsd;
    use unbound_app::theme_driver::{ThemeTransitionDriver, make_theme_snapshot_key};
    use unbound_theme::{
        AccentBrand, ProductPreset, ReducedMotionMode, ThemeKind, ThemeSet, ThemeTransitionConfig,
    };

    // 1. 仅关闭 Movement：折叠面板瞬切，而 ThemeTransitionDriver / ManagedScaleOsd / IdleAutoHideController 保持过渡。
    let mut no_movement = unbound_theme::MotionSettings {
        reduced_motion: ReducedMotionMode::AlwaysOff,
        ..Default::default()
    };
    no_movement.categories.movement.enabled = false;
    let mut ctx_no_mov = AppContext::new(Vec2::new(400.0, 300.0));
    ctx_no_mov.apply_motion_settings(&no_movement);

    let mut pane = CollapsiblePaneAnimator::settled(0.0);
    pane.expand();
    let _ = pane.step(0.016, ctx_no_mov.motion_policy);
    assert!(!pane.is_animating());
    assert!((pane.progress() - 1.0).abs() < 1e-4);

    let mut driver = ThemeTransitionDriver::new(ThemeSet::default_set(), ThemeKind::Dark);
    let dark_key = make_theme_snapshot_key(
        ThemeKind::Dark,
        ProductPreset::Win11,
        AccentBrand::Blue,
        None,
    );
    let light_key = make_theme_snapshot_key(
        ThemeKind::Light,
        ProductPreset::Win11,
        AccentBrand::Blue,
        None,
    );
    let cfg = ThemeTransitionConfig::default();
    let _ = driver.sync_preset_at(dark_key, None, cfg, 0.0, 0.0, ctx_no_mov.motion_policy);
    let theme_outcome =
        driver.sync_preset_at(light_key, None, cfg, 0.016, 0.016, ctx_no_mov.motion_policy);
    assert!(
        theme_outcome.animating,
        "SurfaceFade theme transition should animate when only Movement is off"
    );

    let mut osd = ManagedScaleOsd::new();
    osd.trigger_show(1.25, ctx_no_mov.motion_policy);
    let _ = osd.tick(0.016, ctx_no_mov.motion_policy);
    assert!(osd.needs_animation());

    let mut idle = IdleAutoHideController::new(IdleAutoHideConfig {
        enabled: true,
        idle_delay_ms: 100,
        fade_out_ms: 200,
        fade_in_ms: 100,
        ..Default::default()
    });
    let _ = idle.tick(0.15, ctx_no_mov.motion_policy);
    assert!(idle.opacity() > 0.0 && idle.opacity() < 1.0);
    let _ = MotionCategory::Movement;

    // 2. 仅关闭 SurfaceFade：ThemeTransitionDriver / ManagedScaleOsd / IdleAutoHideController 全部瞬切，而 Movement 保持平滑。
    let mut no_fade = unbound_theme::MotionSettings {
        reduced_motion: ReducedMotionMode::AlwaysOff,
        ..Default::default()
    };
    no_fade.categories.surface_fade.enabled = false;
    let mut ctx_no_fade = AppContext::new(Vec2::new(400.0, 300.0));
    ctx_no_fade.apply_motion_settings(&no_fade);

    let mut pane2 = CollapsiblePaneAnimator::settled(0.0);
    pane2.expand();
    let _ = pane2.step(0.016, ctx_no_fade.motion_policy);
    assert!(
        pane2.is_animating(),
        "Movement should still animate when only SurfaceFade is off"
    );

    let mut driver2 = ThemeTransitionDriver::new(ThemeSet::default_set(), ThemeKind::Dark);
    let _ = driver2.sync_preset_at(dark_key, None, cfg, 0.0, 0.0, ctx_no_fade.motion_policy);
    let theme_outcome2 = driver2.sync_preset_at(
        light_key,
        None,
        cfg,
        0.016,
        0.016,
        ctx_no_fade.motion_policy,
    );
    assert!(!theme_outcome2.animating);

    let mut osd2 = ManagedScaleOsd::new();
    osd2.trigger_show(1.25, ctx_no_fade.motion_policy);
    assert!((osd2.opacity() - 1.0).abs() < 1e-6);
    osd2.begin_fade_out(ctx_no_fade.motion_policy);
    assert!((osd2.opacity() - 0.0).abs() < 1e-6);
    assert!(!osd2.needs_animation());

    let mut idle2 = IdleAutoHideController::new(IdleAutoHideConfig {
        enabled: true,
        idle_delay_ms: 100,
        fade_out_ms: 200,
        fade_in_ms: 100,
        ..Default::default()
    });
    let _ = idle2.tick(0.15, ctx_no_fade.motion_policy);
    assert!(
        (idle2.opacity() - 0.0).abs() < 1e-6,
        "IdleAutoHideController should snap to 0 when SurfaceFade is off"
    );
}
