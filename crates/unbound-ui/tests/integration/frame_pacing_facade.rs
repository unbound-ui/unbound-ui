//! 工单 #1948 回归测试：`unbound-ui` 门面层的 `AppConfig::frame_pacing`、
//! `AppContext::{set_frame_pacing_config, notify_interactive, frame_pacing_telemetry}`
//! 与 `FacadeAppAdapter` 透传契约。

use unbound_app::AppRuntime;
use unbound_math::Vec2;
use unbound_ui::canvas::UiCanvas;
use unbound_ui::desktop::{AppConfig, AppContext, FacadeAppAdapter, UnboundApp};
use unbound_ui::gpu::PresentSyncMode;
use unbound_ui::platform::{FramePacingConfig, FrameRateCap, InteractiveFrameRateCap};

struct FramePacingFacadeApp {
    updated_config: FramePacingConfig,
}

impl UnboundApp for FramePacingFacadeApp {
    fn title(&self) -> &str {
        "FramePacingFacadeApp"
    }

    fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}

    fn on_pointer_move(&mut self, ctx: &mut AppContext, _x: f32, _y: f32) {
        ctx.set_frame_pacing_config(self.updated_config);
        ctx.notify_interactive();
    }
}

#[test]
fn app_config_with_frame_pacing_preserves_custom_policy() {
    let custom = FramePacingConfig {
        base_cap: FrameRateCap::Fixed(120),
        interactive_cap: InteractiveFrameRateCap::FollowInputWithCap(240),
        interactive_tail_ms: 180,
        present_sync_mode: PresentSyncMode::LowLatencyTearing,
        ..FramePacingConfig::default()
    };
    let cfg = AppConfig::default().with_frame_pacing(custom);
    assert_eq!(cfg.frame_pacing, custom);
}

#[test]
fn facade_adapter_propagates_initial_and_runtime_frame_pacing_config() {
    let initial = FramePacingConfig {
        base_cap: FrameRateCap::Fixed(75),
        interactive_cap: InteractiveFrameRateCap::MatchDisplay,
        interactive_tail_ms: 120,
        present_sync_mode: PresentSyncMode::Auto,
        ..FramePacingConfig::default()
    };
    let updated = FramePacingConfig {
        base_cap: FrameRateCap::Fixed(120),
        interactive_cap: InteractiveFrameRateCap::FollowInputWithCap(240),
        interactive_tail_ms: 160,
        present_sync_mode: PresentSyncMode::StrictVSync,
        ..FramePacingConfig::default()
    };

    let cfg = AppConfig::default().with_frame_pacing(initial);
    let adapter = FacadeAppAdapter::new(
        cfg,
        FramePacingFacadeApp {
            updated_config: updated,
        },
    );
    let mut rt = AppRuntime::new(adapter, Vec2::new(400.0, 240.0));
    let _ = rt.frame(0.0);

    // init() 必须把 AppConfig::frame_pacing 同步到 RuntimeAppContext。
    assert_eq!(rt.context().frame_pacing_config(), initial);

    // 指针事件中通过 unbound_ui::AppContext 更新配置并声明交互，应透传至 RuntimeAppContext。
    let _ = rt.pointer_move(Vec2::new(50.0, 50.0));
    assert_eq!(rt.context().frame_pacing_config(), updated);
    assert!(rt.context().frame_pacing_telemetry().display_refresh_hz > 0.0);
}

struct ClickFramePacingApp {
    target_config: FramePacingConfig,
}

impl UnboundApp for ClickFramePacingApp {
    fn title(&self) -> &str {
        "ClickFramePacingApp"
    }

    fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}

    fn on_click(&mut self, ctx: &mut AppContext, _x: f32, _y: f32) {
        ctx.set_frame_pacing_config(self.target_config);
        ctx.notify_interactive();
    }
}

#[test]
fn facade_click_syncs_frame_pacing_without_bypassing_pacer_gate() {
    use std::time::{Duration, Instant};
    use unbound_platform::{FramePacer, apply_frame_pacing_context_sync};

    let target = FramePacingConfig {
        base_cap: FrameRateCap::Fixed(60),
        interactive_cap: InteractiveFrameRateCap::FollowInputWithCap(240),
        present_sync_mode: PresentSyncMode::StrictVSync,
        ..FramePacingConfig::default()
    };
    use unbound_app::{AppContext as RuntimeAppContext, AppEvent, Application};

    let mut adapter = FacadeAppAdapter::new(
        AppConfig::default(),
        ClickFramePacingApp {
            target_config: target,
        },
    );
    let mut rt_ctx = RuntimeAppContext::new(Vec2::new(320.0, 200.0));
    adapter.init(&mut rt_ctx);
    let _ = adapter.reduce(
        &mut (),
        AppEvent::Click {
            node: 0,
            pos: Vec2::new(40.0, 40.0),
            count: 1,
        },
        &mut rt_ctx,
    );

    assert_eq!(rt_ctx.frame_pacing_config(), target);
    let t0 = Instant::now();
    let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
    pacer.on_present(t0);
    pacer.set_animating(false);

    let t_click = t0 + Duration::from_millis(2);
    let recreate = apply_frame_pacing_context_sync(
        &mut pacer,
        Some(rt_ctx.frame_pacing_config()),
        true,
        None,
        t_click,
    );
    assert!(
        recreate,
        "switching Auto -> StrictVSync in on_click must mark swapchain recreate"
    );
    assert_eq!(pacer.pacing_config(), target);
    // 语义化 note_dirty / note_interaction 不得像 request_immediate 那样击穿节拍门控。
    assert!(
        !pacer.should_render(t_click),
        "click pacing sync must respect FramePacer::should_render instead of bypassing with request_immediate"
    );
    assert!(pacer.pending_frame());
}

#[test]
fn app_config_default_frame_pacing_uses_unlimited_interactive_cap_and_retains_escape_hatch() {
    let default_cfg = AppConfig::default();
    assert_eq!(
        default_cfg.frame_pacing.interactive_cap,
        InteractiveFrameRateCap::Unlimited,
        "AppConfig::default().frame_pacing must default to InteractiveFrameRateCap::Unlimited"
    );

    // 验证 notify_interactive() 作为非输入驱动场景逃生舱仍完整可用并透传至 RuntimeAppContext。
    let adapter = FacadeAppAdapter::new(
        default_cfg,
        FramePacingFacadeApp {
            updated_config: FramePacingConfig::default(),
        },
    );
    let mut rt = AppRuntime::new(adapter, Vec2::new(400.0, 240.0));
    let _ = rt.frame(0.0);
    assert_eq!(
        rt.context().frame_pacing_config().interactive_cap,
        InteractiveFrameRateCap::Unlimited
    );
    let _ = rt.pointer_move(Vec2::new(12.0, 12.0));
    assert!(
        rt.context_mut().take_pending_interactive_notify(),
        "notify_interactive() must propagate to RuntimeAppContext"
    );
    assert_eq!(
        rt.context().frame_pacing_config().interactive_cap,
        InteractiveFrameRateCap::Unlimited
    );
}
