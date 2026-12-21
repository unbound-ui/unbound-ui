//! 工单 #1322 独立回归测试：`unbound-ui` 门面默认栈零白屏直出主壳、
//! 显式 opt-in `SplashConfig::enabled()` 状态机与 `AppIcon` 按主题懒解码契约。

use std::time::{Duration, Instant};

use unbound_ui::app::{AppIcon, SplashConfig, SplashController, SplashPhase};
use unbound_ui::desktop::{AppConfig, BackdropPreference, ThemePreference};

#[test]
fn app_config_default_uses_zero_white_flash_direct_shell_without_forced_splash() {
    let cfg = AppConfig::default();
    assert!(
        !cfg.splash.enabled,
        "ADR-0070 evolution: AppConfig::default() must disable forced launch splash"
    );
    assert!(cfg.custom_title_bar);
    assert!(cfg.show_title_bar_icon);
    assert_eq!(cfg.backdrop, BackdropPreference::Mica);
    assert_eq!(cfg.theme_preference, ThemePreference::System);

    let now = Instant::now();
    let ctrl = SplashController::new(cfg.splash, now, unbound_app::MotionPolicy::normal());
    assert_eq!(ctrl.phase(), SplashPhase::Done);
    assert!(!ctrl.is_active());
    assert!(!ctrl.should_skip_underlying_frame());
}

#[test]
fn app_config_opt_in_splash_skips_underlying_frame_only_during_opaque_showing() {
    let cfg = AppConfig {
        splash: SplashConfig::enabled(),
        ..AppConfig::default()
    };
    assert!(cfg.splash.enabled);

    let t0 = Instant::now();
    let mut ctrl = SplashController::new(cfg.splash, t0, unbound_app::MotionPolicy::normal());
    assert_eq!(ctrl.phase(), SplashPhase::Showing);
    assert!(ctrl.should_skip_underlying_frame());

    // 满足最短驻留与就绪后进入淡出，立即停止跳过底层渲染。
    let tick = ctrl.tick(t0 + Duration::from_millis(200), true, true);
    assert!(tick.needs_redraw);
    assert_eq!(ctrl.phase(), SplashPhase::FadingOut);
    assert!(!ctrl.should_skip_underlying_frame());

    // 淡出结束后进入 Done。
    let _ = ctrl.tick(t0 + Duration::from_millis(450), true, true);
    assert_eq!(ctrl.phase(), SplashPhase::Done);
    assert!(!ctrl.should_skip_underlying_frame());
}

#[test]
fn facade_app_icon_decodes_only_requested_theme_on_demand() {
    let icon = AppIcon::framework_default();
    assert!(!icon.is_theme_decoded(false));
    assert!(!icon.is_theme_decoded(true));

    let dark_frame = icon
        .best_frame_for_theme(32, true)
        .expect("dark 32px frame");
    assert_eq!((dark_frame.width, dark_frame.height), (32, 32));
    assert!(icon.is_theme_decoded(true));
    assert!(
        !icon.is_theme_decoded(false),
        "requesting dark theme icon must leave light PNG assets undecoded"
    );
}
