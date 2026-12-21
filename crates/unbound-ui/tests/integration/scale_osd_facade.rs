//! `unbound-ui` 门面 `ScaleOsdConfig` 开关、9 宫格 `RectAnchor` 定位、运行期 `AppContext`
//! 控制方法、自定义 `UnboundApp::draw_scale_osd` 钩子与 L3 离屏像素回归测试（ADR-0081 / #1009）。

use std::sync::{Arc, Mutex};

use unbound_app::prelude::*;
use unbound_app::{AppRuntime, MANAGED_SCALE_OSD_KEY};
use unbound_ui::app::{ScaleOsdConfig, ScaleOsdFrame};
use unbound_ui::canvas::UiCanvas;
use unbound_ui::desktop::{AppConfig, AppContext, FacadeAppAdapter, UnboundApp};
use unbound_ui::math::{Rect, RectAnchor, Vec2};
use unbound_ui::theme::{ThemeKind, Token};

#[derive(Default)]
struct SharedHookState {
    takeover_osd: bool,
    custom_draw_calls: u32,
    last_frame: Option<ScaleOsdFrame>,
    bg_clicks: u32,
    pending_action: Option<PendingAction>,
}

enum PendingAction {
    SetScale(f32),
    SetScaleSilent(f32),
    StepScale(i32),
    SetOsdEnabled(bool),
    SetOsdConfig(ScaleOsdConfig),
    DismissOsd,
}

#[derive(Clone, Default)]
struct FacadeScaleOsdApp {
    shared: Arc<Mutex<SharedHookState>>,
}

impl FacadeScaleOsdApp {
    fn with_takeover(takeover: bool) -> (Self, Arc<Mutex<SharedHookState>>) {
        let shared = Arc::new(Mutex::new(SharedHookState {
            takeover_osd: takeover,
            ..Default::default()
        }));
        (
            Self {
                shared: Arc::clone(&shared),
            },
            shared,
        )
    }
}

impl UnboundApp for FacadeScaleOsdApp {
    fn title(&self) -> &str {
        "ScaleOsd Facade Test"
    }

    fn draw(&mut self, ctx: &AppContext, canvas: &mut UiCanvas<'_>) {
        // 绘制高对比背景条纹，便于 L3 亚克力模糊与纯色回退产生可观测的像素差异。
        let vp = ctx.viewport();
        canvas.rect(vp, 0.0, Token::SURFACE);
        let stripe_w = (vp.size.x * 0.25).max(1.0);
        canvas.rect(
            Rect::new(vp.origin.x + stripe_w, vp.origin.y, stripe_w, vp.size.y),
            0.0,
            Token::ACCENT,
        );
        canvas.rect(
            Rect::new(
                vp.origin.x + stripe_w * 2.0,
                vp.origin.y,
                stripe_w,
                vp.size.y,
            ),
            0.0,
            Token::SURFACE_RAISED,
        );
    }

    fn draw_scale_osd(
        &mut self,
        _ctx: &AppContext,
        frame: &ScaleOsdFrame,
        canvas: &mut UiCanvas<'_>,
    ) -> bool {
        let takeover = {
            let mut st = self.shared.lock().expect("shared state lock");
            st.custom_draw_calls += 1;
            st.last_frame = Some(*frame);
            st.takeover_osd
        };
        if takeover {
            canvas.rect_alpha(frame.pill_rect, 8.0, Token::ACCENT, frame.opacity);
            true
        } else {
            false
        }
    }

    fn on_click(&mut self, _ctx: &mut AppContext, _x: f32, _y: f32) {
        self.shared.lock().expect("shared state lock").bg_clicks += 1;
    }

    fn poll_updates(&mut self, ctx: &mut AppContext) {
        let action = self
            .shared
            .lock()
            .expect("shared state lock")
            .pending_action
            .take();
        if let Some(action) = action {
            match action {
                PendingAction::SetScale(s) => {
                    let _ = ctx.set_ui_scale(s);
                }
                PendingAction::SetScaleSilent(s) => {
                    let _ = ctx.set_ui_scale_silent(s);
                }
                PendingAction::StepScale(d) => {
                    let _ = ctx.step_ui_scale(d);
                }
                PendingAction::SetOsdEnabled(enabled) => {
                    ctx.set_scale_osd_enabled(enabled);
                }
                PendingAction::SetOsdConfig(cfg) => {
                    ctx.set_scale_osd_config(cfg);
                }
                PendingAction::DismissOsd => {
                    ctx.dismiss_scale_osd();
                }
            }
        }
    }
}

#[test]
fn default_app_config_enables_centered_acrylic_scale_osd() {
    let cfg = AppConfig::default();
    assert!(cfg.scale_osd.enabled);
    assert_eq!(cfg.scale_osd.anchor, RectAnchor::Center);
    assert!(cfg.scale_osd.ignore_ui_scale);
    assert!(cfg.scale_osd.ctrl_wheel_zoom);

    let mut rt = AppRuntime::new(
        FacadeAppAdapter::new(cfg, FacadeScaleOsdApp::default()),
        Vec2::new(1000.0, 600.0),
    );
    rt.set_reduced_motion(true);
    let _ = rt.frame(0.0);

    assert!(rt.context().scale_osd_enabled());
    assert_eq!(rt.context().scale_osd_config().anchor, RectAnchor::Center);
    assert!(!rt.context().is_scale_osd_visible());

    let _ = rt.context_mut().set_ui_scale(1.25);
    let report = rt.frame(0.0);
    assert!(rt.context().is_scale_osd_visible());
    let frame = rt
        .context()
        .scale_osd_frame()
        .expect("default ScaleOsd must be visible after set_ui_scale");
    let vp_center = frame.viewport.center();
    let pill_center = frame.pill_rect.center();
    assert!(
        (pill_center.x - vp_center.x).abs() < 1.0 && (pill_center.y - vp_center.y).abs() < 1.0,
        "default ScaleOsd must be centered in viewport"
    );
    assert!(
        report
            .backdrops
            .iter()
            .any(|b| b.node == MANAGED_SCALE_OSD_KEY),
        "default ScaleOsd must emit in-app acrylic BackdropRequest"
    );
}

#[test]
fn app_config_disabled_and_nine_grid_rect_anchors() {
    // 1. AppConfig.scale_osd = ScaleOsdConfig::disabled() 关闭浮层。
    let disabled_cfg = AppConfig {
        scale_osd: ScaleOsdConfig::disabled(),
        ..AppConfig::default()
    };
    assert!(!disabled_cfg.scale_osd.enabled);

    let mut rt_disabled = AppRuntime::new(
        FacadeAppAdapter::new(disabled_cfg, FacadeScaleOsdApp::default()),
        Vec2::new(1000.0, 600.0),
    );
    rt_disabled.set_reduced_motion(true);
    let _ = rt_disabled.frame(0.0);
    assert!(!rt_disabled.context().scale_osd_enabled());
    let _ = rt_disabled.context_mut().set_ui_scale(1.5);
    let report = rt_disabled.frame(0.0);
    assert!(!rt_disabled.context().is_scale_osd_visible());
    assert!(
        !report
            .backdrops
            .iter()
            .any(|b| b.node == MANAGED_SCALE_OSD_KEY)
    );

    // 2. 9 宫格 RectAnchor 位置覆盖：验证每个锚点都落入对应象限/边缘。
    let anchors = [
        RectAnchor::TopLeft,
        RectAnchor::TopCenter,
        RectAnchor::TopRight,
        RectAnchor::CenterLeft,
        RectAnchor::Center,
        RectAnchor::CenterRight,
        RectAnchor::BottomLeft,
        RectAnchor::BottomCenter,
        RectAnchor::BottomRight,
    ];
    for anchor in anchors {
        let cfg =
            AppConfig::default().with_scale_osd(ScaleOsdConfig::default().with_anchor(anchor));
        let mut rt = AppRuntime::new(
            FacadeAppAdapter::new(cfg, FacadeScaleOsdApp::default()),
            Vec2::new(1000.0, 600.0),
        );
        rt.set_reduced_motion(true);
        let _ = rt.frame(0.0);
        let _ = rt.context_mut().set_ui_scale(1.25);
        let _ = rt.frame(0.0);
        let frame = rt
            .context()
            .scale_osd_frame()
            .expect("ScaleOsd should be visible for anchor");
        assert_eq!(frame.anchor, anchor);
        let c = frame.pill_rect.center();
        let vp = frame.viewport;
        match anchor {
            RectAnchor::TopLeft => {
                assert!(c.x < vp.size.x * 0.4 && c.y < vp.size.y * 0.4);
            }
            RectAnchor::TopCenter => {
                assert!((c.x - vp.size.x * 0.5).abs() < 1.0 && c.y < vp.size.y * 0.4);
            }
            RectAnchor::TopRight => {
                assert!(c.x > vp.size.x * 0.6 && c.y < vp.size.y * 0.4);
            }
            RectAnchor::CenterLeft => {
                assert!(c.x < vp.size.x * 0.4 && (c.y - vp.size.y * 0.5).abs() < 1.0);
            }
            RectAnchor::Center => {
                assert!((c.x - vp.size.x * 0.5).abs() < 1.0 && (c.y - vp.size.y * 0.5).abs() < 1.0);
            }
            RectAnchor::CenterRight => {
                assert!(c.x > vp.size.x * 0.6 && (c.y - vp.size.y * 0.5).abs() < 1.0);
            }
            RectAnchor::BottomLeft => {
                assert!(c.x < vp.size.x * 0.4 && c.y > vp.size.y * 0.6);
            }
            RectAnchor::BottomCenter => {
                assert!((c.x - vp.size.x * 0.5).abs() < 1.0 && c.y > vp.size.y * 0.6);
            }
            RectAnchor::BottomRight => {
                assert!(c.x > vp.size.x * 0.6 && c.y > vp.size.y * 0.6);
            }
        }
    }
}

#[test]
fn runtime_scale_osd_controls_and_silent_sync_via_app_context() {
    let (app, shared) = FacadeScaleOsdApp::with_takeover(false);
    let mut rt = AppRuntime::new(
        FacadeAppAdapter::new(AppConfig::default(), app),
        Vec2::new(1000.0, 600.0),
    );
    rt.set_reduced_motion(true);
    let _ = rt.frame(0.0);

    let run_action = |rt: &mut AppRuntime<FacadeAppAdapter<FacadeScaleOsdApp>>,
                      action: PendingAction| {
        shared.lock().expect("shared state lock").pending_action = Some(action);
        rt.invalidate();
        let _ = rt.frame(0.0);
    };

    // 1. 静默缩放：更新 ui_scale 但不唤醒 ScaleOsd。
    run_action(&mut rt, PendingAction::SetScaleSilent(1.5));
    assert!((rt.context().ui_scale - 1.5).abs() < 1e-4);
    assert!(!rt.context().is_scale_osd_visible());

    // 2. 显式 set_ui_scale：唤醒 ScaleOsd。
    run_action(&mut rt, PendingAction::SetScale(1.75));
    assert!((rt.context().ui_scale - 1.75).abs() < 1e-4);
    assert!(rt.context().is_scale_osd_visible());

    // 3. dismiss_scale_osd：立即收起。
    run_action(&mut rt, PendingAction::DismissOsd);
    assert!(!rt.context().is_scale_osd_visible());

    // 4. step_ui_scale：按档位步进并唤醒。
    run_action(&mut rt, PendingAction::StepScale(1));
    assert!((rt.context().ui_scale - 2.0).abs() < 1e-4);
    assert!(rt.context().is_scale_osd_visible());

    // 5. 运行期 set_scale_osd_config 覆盖锚点。
    run_action(
        &mut rt,
        PendingAction::SetOsdConfig(ScaleOsdConfig::default().with_anchor(RectAnchor::TopRight)),
    );
    assert_eq!(rt.context().scale_osd_config().anchor, RectAnchor::TopRight);

    // 6. 运行期 set_scale_osd_enabled(false) 立即隐藏并阻止后续唤醒。
    run_action(&mut rt, PendingAction::SetOsdEnabled(false));
    assert!(!rt.context().scale_osd_enabled());
    assert!(!rt.context().is_scale_osd_visible());

    run_action(&mut rt, PendingAction::StepScale(-1));
    assert!((rt.context().ui_scale - 1.75).abs() < 1e-4);
    assert!(!rt.context().is_scale_osd_visible());
}

#[test]
fn custom_draw_scale_osd_takeover_preserves_managed_lifecycle_and_actions() {
    let (app, shared) = FacadeScaleOsdApp::with_takeover(true);
    let mut rt = AppRuntime::new(
        FacadeAppAdapter::new(AppConfig::default(), app),
        Vec2::new(1000.0, 600.0),
    );
    rt.set_reduced_motion(true);
    let _ = rt.frame(0.0);

    let _ = rt.context_mut().set_ui_scale(1.25);
    let report = rt.frame(0.0);
    assert!(rt.context().is_scale_osd_visible());
    {
        let st = shared.lock().expect("shared state lock");
        assert!(st.custom_draw_calls >= 1);
        assert_eq!(st.last_frame.map(|f| f.percentage), Some(125));
    }
    // 自定义接管返回 true 时不提交框架默认亚克力背板。
    assert!(
        !report
            .backdrops
            .iter()
            .any(|b| b.node == MANAGED_SCALE_OSD_KEY),
        "custom draw_scale_osd returning true must suppress default ScaleOsd acrylic emission"
    );

    // 依然无缝复用框架托管的悬停保活与 + / - / 复位点击动作。
    let frame = rt.context().scale_osd_frame().expect("ScaleOsd visible");
    rt.pointer_move(frame.pill_rect.center());
    assert!(rt.context().scale_osd_state().is_hovered());
    let _ = rt.frame(2.0);
    assert!(rt.context().is_scale_osd_visible());

    let bg_before = shared.lock().expect("shared state lock").bg_clicks;
    rt.pointer_down(frame.zoom_in_rect.center(), PointerButton::Left);
    rt.pointer_up(frame.zoom_in_rect.center(), PointerButton::Left);
    assert!((rt.context().ui_scale - 1.5).abs() < 1e-4);
    assert_eq!(
        shared.lock().expect("shared state lock").bg_clicks,
        bg_before
    );

    let _ = rt.frame(0.0);
    let frame = rt.context().scale_osd_frame().expect("ScaleOsd visible");
    rt.pointer_down(frame.reset_rect.center(), PointerButton::Left);
    rt.pointer_up(frame.reset_rect.center(), PointerButton::Left);
    assert!((rt.context().ui_scale - 1.0).abs() < 1e-4);
    assert_eq!(
        shared.lock().expect("shared state lock").bg_clicks,
        bg_before
    );
}

#[cfg(feature = "offscreen")]
mod offscreen_l3 {
    use super::*;
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};

    fn try_harness(
        cfg: AppConfig,
        app: FacadeScaleOsdApp,
        w: u32,
        h: u32,
    ) -> Option<OffscreenTestHarness<FacadeAppAdapter<FacadeScaleOsdApp>>> {
        match OffscreenTestHarness::try_new(FacadeAppAdapter::new(cfg, app), w, h) {
            Ok(h) => Some(h),
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping L3 ScaleOsd offscreen test: no Vulkan adapter ({reason})");
                None
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        }
    }

    fn pill_physical_rect(frame: &ScaleOsdFrame, effective_scale: f32) -> Rect {
        Rect::new(
            frame.pill_rect.origin.x * effective_scale,
            frame.pill_rect.origin.y * effective_scale,
            frame.pill_rect.size.x * effective_scale,
            frame.pill_rect.size.y * effective_scale,
        )
    }

    #[test]
    fn offscreen_l3_scale_osd_themes_and_acrylic_vs_solid_fallback() {
        let (app, shared) = FacadeScaleOsdApp::with_takeover(false);
        let Some(mut harness) = try_harness(AppConfig::default(), app, 640, 400) else {
            return;
        };
        harness.runtime_mut().set_reduced_motion(true);
        harness
            .runtime_mut()
            .context_mut()
            .set_theme_transition_millis(0);

        // 1. 深色主题：无 OSD 基线 vs 开启应用内亚克力 OSD。
        harness.runtime_mut().set_theme(ThemeKind::Dark);
        let dark_base = harness.render_frame(0.0).expect("render dark baseline");

        let _ = harness.runtime_mut().context_mut().set_ui_scale(1.25);
        let dark_acrylic = harness.render_frame(0.0).expect("render dark acrylic OSD");
        let frame = harness
            .runtime_mut()
            .context()
            .scale_osd_frame()
            .expect("ScaleOsd visible");
        let eff_scale = harness.runtime_mut().context().effective_scale();
        let pill_px = pill_physical_rect(&frame, eff_scale);

        assert!(
            dark_acrylic.diff_region_ratio(&dark_base, pill_px, 4) > 0.25,
            "dark acrylic ScaleOsd must visibly render over background"
        );
        assert!(
            !dark_acrylic.region_is_uniform(pill_px),
            "dark acrylic ScaleOsd must contain non-uniform pill/icon/text detail"
        );

        // 2. 深色主题关闭透明效果：回退纯色底板，像素应与亚克力显著区分。
        harness
            .runtime_mut()
            .context_mut()
            .set_transparency_enabled(false);
        harness.runtime_mut().invalidate();
        let dark_solid = harness.render_frame(0.0).expect("render dark solid OSD");
        assert!(
            dark_solid.diff_region_ratio(&dark_base, pill_px, 4) > 0.25,
            "dark solid fallback ScaleOsd must still visibly render"
        );
        assert!(
            dark_solid.diff_region_ratio(&dark_acrylic, pill_px, 2) > 0.05,
            "disabling transparency must switch ScaleOsd from in-app acrylic to solid fallback"
        );

        // 3. 浅色主题：恢复透明并切换 Light，渲染结果应与深色显著不同。
        harness
            .runtime_mut()
            .context_mut()
            .set_transparency_enabled(true);
        harness.runtime_mut().set_theme(ThemeKind::Light);
        let light_acrylic = harness.render_frame(0.0).expect("render light acrylic OSD");
        assert!(
            light_acrylic.diff_region_ratio(&dark_acrylic, pill_px, 8) > 0.3,
            "light theme ScaleOsd must differ clearly from dark theme"
        );

        // 4. 高对比度主题：自动回退不透明高对比底板且清晰可辨。
        harness.runtime_mut().set_theme(ThemeKind::HighContrast);
        let hc_osd = harness.render_frame(0.0).expect("render high-contrast OSD");
        assert!(
            !hc_osd.region_is_uniform(pill_px),
            "high-contrast ScaleOsd must render crisp non-uniform content"
        );
        assert!(
            hc_osd.diff_region_ratio(&light_acrylic, pill_px, 8) > 0.25,
            "high-contrast ScaleOsd must differ from light acrylic"
        );

        // 5. 自定义 draw_scale_osd 接管：切换 takeover_osd=true 后胶囊区像素明显改变。
        harness.runtime_mut().set_theme(ThemeKind::Dark);
        shared.lock().expect("shared state lock").takeover_osd = true;
        harness.runtime_mut().invalidate();
        let custom_osd = harness.render_frame(0.0).expect("render custom ScaleOsd");
        assert!(
            custom_osd.diff_region_ratio(&dark_acrylic, pill_px, 8) > 0.2,
            "custom draw_scale_osd returning true must replace default pill pixels"
        );
    }

    #[test]
    fn offscreen_l3_scale_osd_constant_physical_size_across_ui_scales() {
        let Some(mut harness) =
            try_harness(AppConfig::default(), FacadeScaleOsdApp::default(), 800, 500)
        else {
            return;
        };
        harness.runtime_mut().set_reduced_motion(true);
        harness.runtime_mut().set_theme(ThemeKind::Dark);

        // 1. ui_scale = 1.0（先切到 1.25 再回到 1.0 以触发 100% OSD 显示）。
        let _ = harness.runtime_mut().context_mut().set_ui_scale(1.25);
        let _ = harness.runtime_mut().context_mut().set_ui_scale(1.0);
        let img_1x = harness.render_frame(0.0).expect("render 1.0x OSD");
        let frame_1x = harness
            .runtime_mut()
            .context()
            .scale_osd_frame()
            .expect("1.0x OSD visible");
        let px_1x =
            pill_physical_rect(&frame_1x, harness.runtime_mut().context().effective_scale());

        // 2. ui_scale = 2.0：反缩放后物理宽高应与 1.0x 保持恒定（216x52）。
        let _ = harness.runtime_mut().context_mut().set_ui_scale(2.0);
        let img_2x = harness.render_frame(0.0).expect("render 2.0x OSD");
        let frame_2x = harness
            .runtime_mut()
            .context()
            .scale_osd_frame()
            .expect("2.0x OSD visible");
        let px_2x =
            pill_physical_rect(&frame_2x, harness.runtime_mut().context().effective_scale());

        assert!(
            (px_1x.size.x - 216.0).abs() <= 1.0 && (px_1x.size.y - 52.0).abs() <= 1.0,
            "1.0x physical pill size expected ~216x52, got {:?}",
            px_1x.size
        );
        assert!(
            (px_2x.size.x - px_1x.size.x).abs() <= 1.0
                && (px_2x.size.y - px_1x.size.y).abs() <= 1.0,
            "2.0x physical pill size {:?} must match 1.0x {:?}",
            px_2x.size,
            px_1x.size
        );
        assert!(
            (px_2x.center().x - px_1x.center().x).abs() <= 1.5
                && (px_2x.center().y - px_1x.center().y).abs() <= 1.5,
            "centered pill physical position must remain stable across ui_scale 1.0 -> 2.0"
        );
        assert!(!img_1x.region_is_uniform(px_1x));
        assert!(!img_2x.region_is_uniform(px_2x));
    }
}
