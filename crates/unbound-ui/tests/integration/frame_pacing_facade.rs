//! 工单 #1948 回归测试：`unbound-ui` 门面层的 `AppConfig::frame_pacing`、
//! `AppContext::{set_frame_pacing_config, notify_interactive, frame_pacing_telemetry}`
//! 与 `FacadeAppAdapter` 透传契约。

use unbound_app::AppRuntime;
use unbound_math::Vec2;
use unbound_ui::{
    AppConfig, AppContext, FacadeAppAdapter, FramePacingConfig, FrameRateCap,
    InteractiveFrameRateCap, PresentSyncMode, UiCanvas, UnboundApp,
};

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
