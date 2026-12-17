//! ADR-0113 骨架屏/加载环 Tier 2 连续保活、`loading_scope` 分级加载与 0-FPS 精确唤醒无头回归测试（#1620）。

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use unbound_app::prelude::TextStyle;
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, ContentPageSpec, ContentTransitionHostDesc,
    CpuRedrawTier, DirtyFlags, EventOutcome, LoadingGateConfig, LoadingOverlayDesc,
    LoadingTierPolicy, MotionPolicy, SkeletonDesc, SkeletonPreset, SpinnerDesc, ViewBuilder,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::ButtonDesc;
use unbound_widgets::diff::SceneDiff;

struct Tier2SkeletonAndSpinnerApp {
    view_calls: Rc<Cell<u32>>,
}

impl Application for Tier2SkeletonAndSpinnerApp {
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

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        self.view_calls.set(self.view_calls.get() + 1);
        ui.skeleton_box(
            1001u64,
            SkeletonDesc::new(Rect::new(0.0, 0.0, 120.0, 16.0)).animated(),
        );
        ui.skeleton_row(1002u64, 160.0, 14.0, 4.0);
        ui.skeleton_circle(1003u64, 32.0);
        ui.skeleton_text(1004u64, 3, 12.0, 6.0);
        ui.skeleton_preset(1005u64, SkeletonPreset::list(2), true);
        ui.spinner(
            1006u64,
            SpinnerDesc::new(Rect::new(0.0, 0.0, 24.0, 24.0), 0.0),
        );
        ui.loading_overlay(
            1007u64,
            LoadingOverlayDesc::new(Rect::new(0.0, 0.0, 240.0, 120.0), true, 0.0),
        );
    }
}

#[test]
fn skeleton_spinner_and_overlay_keep_animating_via_tier2_without_view_rebuild() {
    let view_calls = Rc::new(Cell::new(0));
    let mut rt = AppRuntime::new(
        Tier2SkeletonAndSpinnerApp {
            view_calls: Rc::clone(&view_calls),
        },
        Vec2::new(800.0, 600.0),
    );

    let _first = rt.frame(0.0);
    let initial_calls = view_calls.get();
    assert!(initial_calls >= 1);
    assert!(
        rt.has_active_animations(),
        "visible skeleton/spinner/overlay must keep animations active without mouse/keyboard input"
    );

    let phase_before = rt.shimmer_phase();
    let spin_before = rt.spinner_phase();

    // 连续多帧推进时钟：无鼠键输入下持续产出图元变化，且全部命中 Tier 2 不重建 app.view()。
    for _ in 0..5 {
        let dirty = rt.tick_with_clock(0.05, 0.05);
        assert_ne!(dirty, DirtyFlags::NONE);
        let report = rt.frame(0.0);
        assert_eq!(
            report.cpu_redraw_tier,
            CpuRedrawTier::Tier2DirectPatch,
            "steady skeleton/spinner/overlay frame must hit Tier2DirectPatch"
        );
        assert!(
            report.aux_changed || !matches!(report.diff, SceneDiff::Identical),
            "Tier 2 direct patch must update skeleton/spinner GPU payloads/primitives each tick"
        );
        assert!(
            report.damage_rect.is_none_or(|d| !d.is_empty()),
            "Tier 2 payload update must emit non-empty physical damage rect"
        );
        assert!(
            rt.has_active_animations(),
            "keepalive must remain true across Tier 2 frames"
        );
    }

    assert_eq!(
        view_calls.get(),
        initial_calls,
        "steady-phase shimmer/spinner frames must patch in-place via Tier 2 without calling app.view()"
    );
    assert_ne!(rt.shimmer_phase(), phase_before);
    assert_ne!(rt.spinner_phase(), spin_before);

    // 切换至 reduced_motion 后必须彻底回落 0-FPS。
    rt.set_motion_policy(MotionPolicy::reduced());
    let _ = rt.frame(0.0);
    let _ = rt.tick_with_clock(0.05, 0.05);
    let _ = rt.frame(0.0);
    assert!(
        !rt.has_active_animations(),
        "reduced_motion must drop skeleton/spinner/overlay back to 0-FPS"
    );
}

struct TieredScopeApp {
    loading: bool,
    policy: LoadingTierPolicy,
    view_calls: Rc<Cell<u32>>,
    content_rendered: Rc<Cell<u32>>,
}

impl Application for TieredScopeApp {
    type State = bool;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        self.loading
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Custom { id: 1, .. } => {
                *state = false;
                EventOutcome::new(DirtyFlags::ALL)
            }
            AppEvent::Custom { id: 2, .. } => {
                *state = true;
                EventOutcome::new(DirtyFlags::ALL)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        self.view_calls.set(self.view_calls.get() + 1);
        let content_rendered = Rc::clone(&self.content_rendered);
        ui.loading_scope(2001u64, *state, self.policy.clone(), |body| {
            content_rendered.set(content_rendered.get() + 1);
            body.text(2002u64, "Loaded Content", TextStyle::default());
        });
    }
}

#[test]
fn pending_delay_is_zero_fps_and_tiered_spinner_to_skeleton_shares_min_visible_ms() {
    let view_calls = Rc::new(Cell::new(0));
    let content_rendered = Rc::new(Cell::new(0));
    let policy = LoadingTierPolicy::tiered_spinner_to_skeleton(150, 450, SkeletonPreset::list(3))
        .with_min_visible_ms(300);

    let mut rt = AppRuntime::new(
        TieredScopeApp {
            loading: true,
            policy,
            view_calls: Rc::clone(&view_calls),
            content_rendered: Rc::clone(&content_rendered),
        },
        Vec2::new(800.0, 600.0),
    );

    // 1. 初始帧处于 PendingDelay（0..150ms）：必须保持 0-FPS 休眠，仅通过 next_wake_in 精确唤醒。
    let _ = rt.frame(0.0);
    assert!(
        !rt.has_active_animations(),
        "PendingDelay must NOT set has_active_animations() (0-FPS sleep)"
    );
    let wake1 = rt.next_wake_in();
    assert_eq!(
        wake1,
        Some(Duration::from_millis(150)),
        "PendingDelay must schedule exact single-shot wake for T1"
    );
    assert_eq!(content_rendered.get(), 0);

    // 推进 60ms（仍未满 150ms）：仍保持 0-FPS，剩余唤醒缩减至 90ms，不触发重建。
    let calls_before_wait = view_calls.get();
    let d_wait = rt.tick_with_clock(0.06, 0.06);
    assert_eq!(d_wait, DirtyFlags::NONE);
    assert!(!rt.has_active_animations());
    assert_eq!(rt.next_wake_in(), Some(Duration::from_millis(90)));
    assert_eq!(view_calls.get(), calls_before_wait);

    // 2. 再推进 90ms 精准到达 T1（150ms）：跃迁至 Visible (Initial = Spinner)，并开启连续保活。
    let d_t1 = rt.tick_with_clock(0.09, 0.09);
    assert_ne!(d_t1, DirtyFlags::NONE);
    let _ = rt.frame(0.0);
    assert!(
        rt.has_active_animations(),
        "Visible T1 Spinner must keep animations active"
    );
    let wake_t2 = rt.next_wake_in();
    assert!(
        wake_t2.is_some_and(|d| d > Duration::ZERO && d <= Duration::from_millis(450)),
        "T1 Visible must schedule non-zero wake for T2 escalation, got {wake_t2:?}"
    );

    // 同阶段（T1 Spinner）推进若干小步：必须命中 Tier 2 原地覆写，不触发 app.view() 重建。
    let calls_at_t1 = view_calls.get();
    for _ in 0..4 {
        let _ = rt.tick_with_clock(0.05, 0.05);
        let rep = rt.frame(0.0);
        assert_eq!(rep.cpu_redraw_tier, CpuRedrawTier::Tier2DirectPatch);
        assert!(rep.aux_changed || !matches!(rep.diff, SceneDiff::Identical));
        assert!(rep.damage_rect.is_none_or(|d| !d.is_empty()));
        assert!(rt.has_active_animations());
    }
    assert_eq!(
        view_calls.get(),
        calls_at_t1,
        "steady T1 spinner frames must use Tier 2 without calling app.view()"
    );

    // 3. 越过 T2 升级阈值（累计已过 200ms，再推进 260ms 越过 450ms）：触发结构重建升级至 T2 Skeleton。
    let d_t2 = rt.tick_with_clock(0.26, 0.26);
    assert_ne!(d_t2, DirtyFlags::NONE);
    let _ = rt.frame(0.0);
    assert!(
        view_calls.get() > calls_at_t1,
        "T1 -> T2 escalation must trigger view rebuild to switch placeholder to Skeleton"
    );
    assert!(rt.has_active_animations());

    // T2 Skeleton 同阶段推进：同样走 Tier 2 原地覆写，零 app.view() 重建。
    let calls_at_t2 = view_calls.get();
    for _ in 0..3 {
        let _ = rt.tick_with_clock(0.05, 0.05);
        let rep = rt.frame(0.0);
        assert_eq!(rep.cpu_redraw_tier, CpuRedrawTier::Tier2DirectPatch);
        assert!(rep.aux_changed || !matches!(rep.diff, SceneDiff::Identical));
        assert!(rep.damage_rect.is_none_or(|d| !d.is_empty()));
        assert!(rt.has_active_animations());
    }
    assert_eq!(
        view_calls.get(),
        calls_at_t2,
        "steady T2 skeleton frames must use Tier 2 without calling app.view()"
    );

    // 4. 在 T2 阶段标记数据就绪：因自 T1 起已累计 > 300ms（共享单次 min_visible_ms），
    //    立刻进入 Revealing 并挂载真实内容，无需二次罚等！
    let _ = rt.dispatch(AppEvent::Custom {
        id: 1,
        payload: String::new(),
    });
    let _ = rt.frame(0.0);
    assert!(
        content_rendered.get() >= 1,
        "shared min_visible_ms already satisfied since T1; content must immediately become ready"
    );

    // 推进至完全收敛到 Ready：必须彻底回落 0-FPS（has_active_animations == false 且 next_wake_in == None）。
    for _ in 0..40 {
        let _ = rt.tick_with_clock(0.05, 0.05);
        let _ = rt.frame(0.0);
        if !rt.has_active_animations() && rt.next_wake_in().is_none() {
            break;
        }
    }
    assert!(
        !rt.has_active_animations(),
        "Ready state must settle to 0-FPS"
    );
    assert_eq!(
        rt.next_wake_in(),
        None,
        "Ready state must have no residual discrete wake timer"
    );
}

struct HostTieredApp {
    loading: bool,
    view_calls: Rc<Cell<u32>>,
}

impl Application for HostTieredApp {
    type State = bool;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        self.loading
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Custom { id: 1, .. } = event {
            *state = false;
            return EventOutcome::new(DirtyFlags::ALL);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        self.view_calls.set(self.view_calls.get() + 1);
        let desc = ContentTransitionHostDesc::tabs(
            vec![
                ContentPageSpec::new(1)
                    .with_loading(*state)
                    .with_loading_config(LoadingGateConfig::immediate().with_min_visible_ms(100))
                    .with_loading_preset(SkeletonPreset::settings_cards(2)),
            ],
            1,
        );
        ui.content_transition_host(3001u64, desc, |page_ui, _id| {
            page_ui.text(3002u64, "Page Ready", TextStyle::default());
        });
    }
}

#[test]
fn content_transition_host_loading_keeps_animating_via_tier2_and_settles_to_zero_fps() {
    let view_calls = Rc::new(Cell::new(0));
    let mut rt = AppRuntime::new(
        HostTieredApp {
            loading: true,
            view_calls: Rc::clone(&view_calls),
        },
        Vec2::new(800.0, 600.0),
    );

    let _ = rt.frame(0.0);
    assert!(
        rt.has_active_animations(),
        "ContentTransitionHost in Visible loading phase must keep animating without input"
    );

    let calls_after_init = view_calls.get();
    for _ in 0..4 {
        let _ = rt.tick_with_clock(0.05, 0.05);
        let rep = rt.frame(0.0);
        assert_eq!(rep.cpu_redraw_tier, CpuRedrawTier::Tier2DirectPatch);
        assert!(rep.aux_changed || !matches!(rep.diff, SceneDiff::Identical));
        assert!(rep.damage_rect.is_none_or(|d| !d.is_empty()));
        assert!(rt.has_active_animations());
    }
    assert_eq!(
        view_calls.get(),
        calls_after_init,
        "ContentTransitionHost steady loading shimmer must run on Tier 2 without calling app.view()"
    );

    // 标记就绪并推进至 Ready，确认回落 0-FPS。
    let _ = rt.dispatch(AppEvent::Custom {
        id: 1,
        payload: String::new(),
    });
    let _ = rt.frame(0.0);
    for _ in 0..40 {
        let _ = rt.tick_with_clock(0.05, 0.05);
        let _ = rt.frame(0.0);
        if !rt.has_active_animations() && rt.next_wake_in().is_none() {
            break;
        }
    }
    assert!(!rt.has_active_animations());
    assert_eq!(rt.next_wake_in(), None);
}

struct LoadingButtonApp {
    view_calls: Rc<Cell<u32>>,
}

impl Application for LoadingButtonApp {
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

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        self.view_calls.set(self.view_calls.get() + 1);
        let btn =
            ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Submitting").with_loading(true);
        ui.add(4001u64, btn);
    }
}

#[test]
fn button_with_loading_keeps_spinning_via_tier2_and_stops_on_reduced_motion() {
    let view_calls = Rc::new(Cell::new(0));
    let mut rt = AppRuntime::new(
        LoadingButtonApp {
            view_calls: Rc::clone(&view_calls),
        },
        Vec2::new(640.0, 480.0),
    );

    let _ = rt.frame(0.0);
    let calls_after_init = view_calls.get();
    assert!(
        rt.has_active_animations(),
        "ButtonDesc::with_loading(true) must keep animations active without mouse input"
    );

    for _ in 0..4 {
        let dirty = rt.tick_with_clock(0.05, 0.05);
        assert_ne!(dirty, DirtyFlags::NONE);
        let rep = rt.frame(0.0);
        assert_eq!(
            rep.cpu_redraw_tier,
            CpuRedrawTier::Tier2DirectPatch,
            "loading button rotation must hit Tier2DirectPatch"
        );
        assert!(
            rep.aux_changed || !matches!(rep.diff, SceneDiff::Identical),
            "loading button spinner arc payload must advance via Tier 2"
        );
        assert!(
            rep.damage_rect.is_none_or(|d| !d.is_empty()),
            "loading button Tier 2 update must emit non-empty physical damage rect"
        );
        assert!(rt.has_active_animations());
    }
    assert_eq!(
        view_calls.get(),
        calls_after_init,
        "loading button rotation must patch in-place via Tier 2 without calling app.view()"
    );

    // 开启 reduced_motion 后回落 0-FPS。
    rt.set_motion_policy(MotionPolicy::reduced());
    let _ = rt.frame(0.0);
    let _ = rt.tick_with_clock(0.05, 0.05);
    let _ = rt.frame(0.0);
    assert!(
        !rt.has_active_animations(),
        "ButtonDesc::with_loading(true) must drop to 0-FPS under reduced_motion"
    );
}

struct InheritedHostApp {
    loading: bool,
    override_delay_ms: Option<u32>,
}

impl Application for InheritedHostApp {
    type State = bool;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        self.loading
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let mut page = ContentPageSpec::new(1)
            .with_loading(*state)
            .with_loading_preset(SkeletonPreset::list(2));
        if let Some(ms) = self.override_delay_ms {
            page = page.with_loading_config(LoadingGateConfig::default().with_delay_ms(ms));
        }
        let desc = ContentTransitionHostDesc::tabs(vec![page], 1);
        ui.content_transition_host(4001u64, desc, |page_ui, _id| {
            page_ui.text(4002u64, "Inherited Host Ready", TextStyle::default());
        });
    }
}

#[test]
fn content_transition_host_inherits_ctx_loading_feedback_policy_and_honors_override() {
    use unbound_app::{LoadingFeedbackPolicy, LoadingFeedbackSettings};

    // 1. 未显式覆写延迟时继承 ctx.loading_feedback_policy()（设置为 600ms）。
    let mut rt = AppRuntime::new(
        InheritedHostApp {
            loading: true,
            override_delay_ms: None,
        },
        Vec2::new(800.0, 600.0),
    );
    rt.apply_loading_feedback_settings(&LoadingFeedbackSettings {
        delay_ms: 600,
        min_visible_ms: 200,
    });
    assert_eq!(
        rt.loading_feedback_policy(),
        LoadingFeedbackPolicy::new(600, 200)
    );

    let _ = rt.frame(0.0);
    // 推进 300ms（已超过硬编码默认 250ms，但仍小于继承的 600ms）：应仍处于 PendingDelay，零连续保活。
    let _ = rt.tick_with_clock(0.30, 0.30);
    let _ = rt.frame(0.0);
    assert!(
        !rt.has_active_animations(),
        "inherited 600ms delay must keep host in silent PendingDelay at 300ms"
    );

    // 再推进 350ms（累计 650ms >= 600ms）：进入可见骨架阶段，开启连续保活。
    let _ = rt.tick_with_clock(0.35, 0.35);
    let _ = rt.frame(0.0);
    assert!(
        rt.has_active_animations(),
        "inherited 600ms delay must reveal placeholder after 650ms"
    );

    // 2. 显式覆写为 100ms 时优先于全局 600ms 策略。
    let mut rt_override = AppRuntime::new(
        InheritedHostApp {
            loading: true,
            override_delay_ms: Some(100),
        },
        Vec2::new(800.0, 600.0),
    );
    rt_override.set_loading_feedback_policy(LoadingFeedbackPolicy::new(600, 200));
    let _ = rt_override.frame(0.0);
    let _ = rt_override.tick_with_clock(0.15, 0.15);
    let _ = rt_override.frame(0.0);
    assert!(
        rt_override.has_active_animations(),
        "explicit 100ms loading_config override must take precedence over global 600ms policy"
    );
}

struct InheritedScopeApp {
    loading: bool,
}

impl Application for InheritedScopeApp {
    type State = bool;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        self.loading
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.loading_scope_default(5001u64, *state, Some(SkeletonPreset::list(2)), |body| {
            body.text(5002u64, "Scope Ready", TextStyle::default());
        });
    }
}

#[test]
fn loading_scope_inherits_ctx_loading_feedback_policy_and_honors_override() {
    use unbound_app::{LoadingFeedbackPolicy, LoadingScopeState};

    // 1. 直接验证 LoadingScopeState::sync_with_loading_policy 继承与覆写优先级。
    let global = LoadingFeedbackPolicy::new(500, 300);
    let mut scope = LoadingScopeState::new();
    let gate_inherited = scope.sync_with_loading_policy(true, None, global, MotionPolicy::normal());
    assert_eq!(gate_inherited.config().delay_ms, 500);
    assert_eq!(gate_inherited.config().min_visible_ms, 300);

    let explicit = LoadingTierPolicy::silent_then_spinner(100).with_min_visible_ms(120);
    let gate_override =
        scope.sync_with_loading_policy(true, Some(&explicit), global, MotionPolicy::normal());
    assert_eq!(gate_override.config().delay_ms, 100);
    assert_eq!(gate_override.config().min_visible_ms, 120);

    // 2. 验证 ViewBuilder::loading_scope_default 端到端继承运行时策略。
    let mut rt = AppRuntime::new(InheritedScopeApp { loading: true }, Vec2::new(800.0, 600.0));
    rt.set_loading_feedback_policy(LoadingFeedbackPolicy::new(500, 200));
    let _ = rt.frame(0.0);
    let _ = rt.tick_with_clock(0.30, 0.30);
    let _ = rt.frame(0.0);
    assert!(
        !rt.has_active_animations(),
        "loading_scope_default must remain silent at 300ms under 500ms global policy"
    );
    let _ = rt.tick_with_clock(0.25, 0.25);
    let _ = rt.frame(0.0);
    assert!(
        rt.has_active_animations(),
        "loading_scope_default must enter Visible phase at 550ms under 500ms global policy"
    );
}

struct TileGridAndBoxSkeletonApp {
    view_calls: Rc<Cell<u32>>,
}

impl Application for TileGridAndBoxSkeletonApp {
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

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        self.view_calls.set(self.view_calls.get() + 1);
        ui.skeleton_box(
            6001u64,
            SkeletonDesc::new(Rect::new(0.0, 0.0, 180.0, 16.0)).animated(),
        );
        ui.skeleton_preset(6002u64, SkeletonPreset::tile_grid(3, 6), true);
    }
}

#[test]
fn decorative_motion_disabled_stops_skeleton_widgets_at_zero_fps_and_tile_grid_patches_via_tier2() {
    use unbound_anim::{CategoryMotionPolicy, MotionCategory};
    use unbound_theme::Token;

    let view_calls = Rc::new(Cell::new(0));
    let mut rt = AppRuntime::new(
        TileGridAndBoxSkeletonApp {
            view_calls: Rc::clone(&view_calls),
        },
        Vec2::new(800.0, 600.0),
    );

    let _ = rt.frame(0.0);
    let initial_calls = view_calls.get();
    assert!(
        rt.has_active_animations(),
        "TileGrid and SkeletonBox must keep animating under normal MotionPolicy"
    );

    // 稳态推进：TileGrid 与 SkeletonBox 均通过 Tier 2 直接补丁推进，零 app.view() 重建。
    for _ in 0..4 {
        let dirty = rt.tick_with_clock(0.05, 0.05);
        assert_ne!(dirty, DirtyFlags::NONE);
        let rep = rt.frame(0.0);
        assert_eq!(rep.cpu_redraw_tier, CpuRedrawTier::Tier2DirectPatch);
        assert!(rep.aux_changed || !matches!(rep.diff, SceneDiff::Identical));
        assert!(rt.has_active_animations());
    }
    assert_eq!(view_calls.get(), initial_calls);

    // 验证物理统一波前载荷：纯水平 0° 且使用专用 SKELETON_BASE / SKELETON_SHIMMER 令牌。
    let payloads = &rt.scene().payloads;
    assert!(
        !payloads.is_empty(),
        "animated TileGrid/SkeletonBox must emit mirrored gradient payloads"
    );
    for pl in payloads {
        assert!(pl.is_mirrored_gradient());
        assert_eq!(pl.p0[1], 0.0);
        assert_eq!(pl.p1[1], 0.0);
        assert_eq!(
            pl.gradient_tokens(),
            (
                u32::from(Token::SKELETON_BASE.raw()),
                u32::from(Token::SKELETON_SHIMMER.raw()),
            )
        );
    }

    // 仅关闭 MotionCategory::Decorative（不开启全局 reduced_motion）：骨架控件必须立即停止保活，回落 0-FPS。
    let deco_off = MotionPolicy::normal().with_category(
        MotionCategory::Decorative,
        CategoryMotionPolicy::new(false, 1.0),
    );
    assert!(!deco_off.reduced_motion);
    rt.set_motion_policy(deco_off);
    let _ = rt.frame(0.0);
    let _ = rt.tick_with_clock(0.05, 0.05);
    let _ = rt.frame(0.0);
    assert!(
        !rt.has_active_animations(),
        "disabling MotionCategory::Decorative must drop SkeletonBoxWidget and SkeletonPresetWidget to 0-FPS"
    );
    assert!(
        rt.scene().payloads.is_empty(),
        "disabling MotionCategory::Decorative must degrade skeletons to static base blocks with 0 payloads"
    );
}

#[test]
fn decorative_motion_disabled_stops_host_loading_placeholder_at_zero_fps() {
    use unbound_anim::{CategoryMotionPolicy, MotionCategory};

    let view_calls = Rc::new(Cell::new(0));
    let mut rt = AppRuntime::new(
        HostTieredApp {
            loading: true,
            view_calls: Rc::clone(&view_calls),
        },
        Vec2::new(800.0, 600.0),
    );

    let _ = rt.frame(0.0);
    assert!(
        rt.has_active_animations(),
        "HostLoadingPlaceholderWidget must keep animating under normal MotionPolicy"
    );
    assert!(
        !rt.scene().payloads.is_empty(),
        "animated HostLoadingPlaceholderWidget must emit mirrored gradient payloads"
    );

    // 仅关闭 MotionCategory::Decorative（不开启全局 reduced_motion）：宿主占位控件必须回落 0-FPS 且载荷归零。
    let deco_off = MotionPolicy::normal().with_category(
        MotionCategory::Decorative,
        CategoryMotionPolicy::new(false, 1.0),
    );
    assert!(!deco_off.reduced_motion);
    rt.set_motion_policy(deco_off);
    let _ = rt.frame(0.0);
    let _ = rt.tick_with_clock(0.05, 0.05);
    let _ = rt.frame(0.0);
    assert!(
        !rt.has_active_animations(),
        "disabling MotionCategory::Decorative must drop HostLoadingPlaceholderWidget to 0-FPS"
    );
    assert!(
        rt.scene().payloads.is_empty(),
        "disabling MotionCategory::Decorative must degrade HostLoadingPlaceholderWidget to 0 payloads"
    );
}
