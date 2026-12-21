//! ADR-0107 CPU 两级零布局局部重绘快路径（Tier 1 / Tier 2）、自动物理像素脏区推导与
//! Lavapipe L3 离屏逐像素一致性端到端回归测试。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use unbound_app::{
    AnimationDemand, AppContext, AppEvent, AppRuntime, Application, CpuRedrawTier, DirtyFlags,
    EventOutcome, SettingsUpdateHero, ViewBuilder,
};
use unbound_icons::{AnimatedIconPreset, FluentIcon};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::diff::SceneDiff;
use unbound_widgets::{
    AnimatedIconDesc, ButtonDesc, ControlState, SettingsIconSlot, SpinnerDesc, TextCtx, UiWidget,
    WidgetOutput, WidgetTickOutcome, primitive,
};

#[derive(Clone, Copy, Debug)]
struct MovingBoxWidget {
    phase: f32,
}

impl UiWidget for MovingBoxWidget {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(64.0, 48.0)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        WidgetOutput {
            primitives: vec![primitive::surface(
                Rect::new(
                    rect.origin.x + self.phase * 20.0,
                    rect.origin.y + 8.0,
                    32.0,
                    32.0,
                ),
                4.0,
                Token::PRIMARY,
                10,
            )],
            ..Default::default()
        }
    }
}

struct Tier1CustomPaintApp {
    view_calls: Arc<AtomicUsize>,
}

impl Application for Tier1CustomPaintApp {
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
        self.view_calls.fetch_add(1, Ordering::Relaxed);
        view.request_animation_demand(AnimationDemand::Continuous);
        let phase = (view.ctx.elapsed_secs.rem_euclid(1.0)) as f32;
        view.button(10, ButtonDesc::label("Static Action"));
        view.add(11, MovingBoxWidget { phase });
    }
}

#[test]
fn tier1_paint_only_skips_layout_and_hit_router_and_derives_damage_rect() {
    let view_calls = Arc::new(AtomicUsize::new(0));
    let mut rt = AppRuntime::new(
        Tier1CustomPaintApp {
            view_calls: Arc::clone(&view_calls),
        },
        Vec2::new(800.0, 600.0),
    );

    let first = rt.frame(0.0);
    assert_eq!(first.cpu_redraw_tier, CpuRedrawTier::FullRebuild);
    assert_eq!(view_calls.load(Ordering::Relaxed), 1);

    for step in 1..=2u64 {
        let _ = rt.tick_with_clock(0.05, 0.05);
        let report = rt.frame(0.0);
        assert_eq!(
            report.cpu_redraw_tier,
            CpuRedrawTier::Tier1ZeroLayout,
            "pure PAINT continuous animation must hit CPU Tier 1 zero-layout fast path"
        );
        assert_eq!(rt.tier1_zero_layout_frames(), step);
        assert!(
            rt.hit_router_skipped_frames() >= step,
            "unchanged hit regions on Tier 1 frame must skip HitRouter rebuild"
        );
        assert!(
            matches!(report.diff, SceneDiff::Ranges(_)),
            "Tier 1 paint-only animation must emit SceneDiff::Ranges, got {:?}",
            report.diff
        );
        let dmg = report
            .damage_rect
            .expect("Tier 1 frame must derive a localized physical DamageRect");
        assert!(
            !dmg.is_empty(),
            "moving primitive must produce non-empty damage"
        );
        assert!(
            dmg.area() < (800 * 600) / 10,
            "derived damage rect must remain localized, got {:?} (area={})",
            dmg,
            dmg.area()
        );
    }
}

struct BuiltinTier2HeroApp {
    view_calls: Arc<AtomicUsize>,
}

impl Application for BuiltinTier2HeroApp {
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
        self.view_calls.fetch_add(1, Ordering::Relaxed);
        let hero = SettingsUpdateHero::new(
            SettingsIconSlot::fluent(FluentIcon::Sync),
            "Updates",
            "Checking for updates",
            101,
            "Check for updates",
        )
        .with_checking(true);
        view.settings_update_hero(100, hero);
        view.spinner(102, SpinnerDesc::spinning(Rect::new(0.0, 0.0, 24.0, 24.0)));
        view.animated_icon(
            103,
            AnimatedIconDesc::new(Rect::new(0.0, 0.0, 24.0, 24.0))
                .with_preset(AnimatedIconPreset::SyncSpin),
        );
    }
}

#[test]
fn tier2_builtin_animations_skip_app_view_and_resume_after_external_dirty() {
    let view_calls = Arc::new(AtomicUsize::new(0));
    let mut rt = AppRuntime::new(
        BuiltinTier2HeroApp {
            view_calls: Arc::clone(&view_calls),
        },
        Vec2::new(800.0, 600.0),
    );

    let first = rt.frame(0.0);
    assert_eq!(first.cpu_redraw_tier, CpuRedrawTier::FullRebuild);
    assert_eq!(view_calls.load(Ordering::Relaxed), 1);

    // 连续 3 帧纯内置动画推进：跳过 app.view()、布局与 HitRouter，并推导局部物理像素脏区。
    for step in 1..=3u64 {
        let _ = rt.tick_with_clock(0.05, 0.05);
        let report = rt.frame(0.0);
        assert_eq!(
            report.cpu_redraw_tier,
            CpuRedrawTier::Tier2DirectPatch,
            "pure built-in animation tick must hit CPU Tier 2 direct patch"
        );
        assert_eq!(
            view_calls.load(Ordering::Relaxed),
            1,
            "Tier 2 direct patch must skip app.view()"
        );
        assert_eq!(rt.tier2_direct_patch_frames(), step);
        let dmg = report
            .damage_rect
            .expect("Tier 2 direct patch must derive a localized physical DamageRect");
        assert!(
            !dmg.is_empty(),
            "Tier 2 animation frame must have non-empty damage"
        );
        assert!(
            !dmg.exceeds_area_ratio(800, 600, 0.40),
            "Tier 2 built-in animation damage must stay under 40% viewport area, got {:?}",
            dmg
        );
    }

    // 外部业务主动标 PAINT 脏：本帧必须自动退回 Tier 1 重跑 app.view()，不遗漏外部状态变更。
    rt.invalidate_paint();
    let _ = rt.tick_with_clock(0.05, 0.05);
    let external = rt.frame(0.0);
    assert_eq!(external.cpu_redraw_tier, CpuRedrawTier::Tier1ZeroLayout);
    assert_eq!(view_calls.load(Ordering::Relaxed), 2);

    // 外部脏消费完毕后，下一帧纯内置动画自动恢复 Tier 2。
    let _ = rt.tick_with_clock(0.05, 0.05);
    let resumed = rt.frame(0.0);
    assert_eq!(resumed.cpu_redraw_tier, CpuRedrawTier::Tier2DirectPatch);
    assert_eq!(view_calls.load(Ordering::Relaxed), 2);
}

#[derive(Clone, Debug)]
struct ChangingPrimCountWidget;

#[derive(Clone, Copy, Debug, Default)]
struct ChangingPrimCountState {
    step: u32,
}

impl UiWidget for ChangingPrimCountWidget {
    type State = ChangingPrimCountState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(48.0, 48.0)
    }

    fn tick(
        &self,
        state: &mut Self::State,
        dt: f32,
        _policy: unbound_anim::MotionPolicy,
    ) -> WidgetTickOutcome {
        if dt > 0.0 {
            state.step = state.step.saturating_add(1);
            WidgetTickOutcome::repaint_and_continue()
        } else {
            WidgetTickOutcome {
                repaint: false,
                relayout: false,
                keep_animating: true,
            }
        }
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        true
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut primitives = vec![primitive::surface(rect, 4.0, Token::PRIMARY, 10)];
        if state.step >= 1 {
            primitives.push(primitive::surface(
                Rect::new(rect.origin.x + 8.0, rect.origin.y + 8.0, 16.0, 16.0),
                2.0,
                Token::TEXT_PRIMARY,
                11,
            ));
        }
        WidgetOutput {
            primitives,
            ..Default::default()
        }
    }
}

struct FallbackTestApp {
    view_calls: Arc<AtomicUsize>,
}

impl Application for FallbackTestApp {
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
        self.view_calls.fetch_add(1, Ordering::Relaxed);
        view.add(201, ChangingPrimCountWidget);
    }
}

#[test]
fn tier2_automatically_falls_back_when_primitive_count_changes() {
    let view_calls = Arc::new(AtomicUsize::new(0));
    let mut rt = AppRuntime::new(
        FallbackTestApp {
            view_calls: Arc::clone(&view_calls),
        },
        Vec2::new(400.0, 300.0),
    );

    let first = rt.frame(0.0);
    assert_eq!(first.cpu_redraw_tier, CpuRedrawTier::FullRebuild);
    assert_eq!(view_calls.load(Ordering::Relaxed), 1);

    // 第 2 帧控件图元数从 1 变为 2：Tier 2 自动检测不匹配并无感退回 Tier 1，输出完整新场景。
    let _ = rt.tick_with_clock(0.05, 0.05);
    let second = rt.frame(0.0);
    assert_eq!(rt.tier2_fallback_count(), 1);
    assert_eq!(second.cpu_redraw_tier, CpuRedrawTier::Tier1ZeroLayout);
    assert_eq!(view_calls.load(Ordering::Relaxed), 2);
    assert_eq!(second.diff, SceneDiff::Whole);
    assert_eq!(second.damage_rect, None);
    assert_eq!(second.primitives, first.primitives + 1);
}

#[cfg(feature = "offscreen-test")]
#[test]
fn l3_offscreen_settings_update_hero_partial_vs_full_redraw_pixel_parity() {
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};

    let full_views = Arc::new(AtomicUsize::new(0));
    let partial_views = Arc::new(AtomicUsize::new(0));

    let mut full = match OffscreenTestHarness::try_new(
        BuiltinTier2HeroApp {
            view_calls: Arc::clone(&full_views),
        },
        640,
        360,
    ) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(_)) => return,
        Err(err) => panic!("OffscreenTestHarness (full) init failed: {err}"),
    };
    let mut partial = match OffscreenTestHarness::try_new(
        BuiltinTier2HeroApp {
            view_calls: Arc::clone(&partial_views),
        },
        640,
        360,
    ) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(_)) => return,
        Err(err) => panic!("OffscreenTestHarness (partial) init failed: {err}"),
    };
    partial.set_partial_redraw_enabled(true);

    // 首帧均执行全帧初始化。
    let full_img0 = full.render_frame(0.0).expect("full frame 0");
    let partial_img0 = partial.render_frame(0.0).expect("partial frame 0");
    assert_eq!(full_img0.rgba, partial_img0.rgba);
    assert_eq!(
        partial.last_gpu_render_damage(),
        None,
        "first frame must always perform full-frame CLEAR initialization"
    );

    // 后续 3 帧旋转动画：full 强制完整 CPU 重建 + 全帧 GPU 渲染，partial 走 CPU Tier 2 + GPU 局部重绘，逐像素 0 差异。
    for frame_idx in 1..=3u64 {
        full.runtime_mut().invalidate();
        let full_img = full.render_frame(0.05).expect("full anim frame");
        let partial_img = partial.render_frame(0.05).expect("partial anim frame");

        let diff_pixels = full_img
            .rgba
            .chunks_exact(4)
            .zip(partial_img.rgba.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(
            diff_pixels, 0,
            "frame {frame_idx}: partial redraw diverged from full redraw by {diff_pixels} pixels"
        );
        assert!(
            partial.last_gpu_render_damage().is_some(),
            "frame {frame_idx}: GPU must execute partial redraw (full fallback reason: {:?})",
            partial.last_gpu_full_redraw_reason()
        );
        assert_eq!(
            partial.runtime_mut().tier2_direct_patch_frames(),
            frame_idx,
            "frame {frame_idx}: CPU must execute Tier 2 direct patch"
        );
        assert_eq!(
            partial_views.load(Ordering::Relaxed),
            1,
            "frame {frame_idx}: Tier 2 must skip app.view()"
        );
        assert_eq!(
            full_views.load(Ordering::Relaxed),
            (frame_idx + 1) as usize,
            "frame {frame_idx}: full reference harness must rebuild app.view() every frame"
        );
    }
}
