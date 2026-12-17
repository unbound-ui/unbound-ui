//! 全局表面材质体系（ADR-0085）L2 运行时场景采集契约测试。

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::{AppEvent, AppRuntime, Application, EventOutcome, WidgetSpec};
use unbound_math::{Rect, Vec2};
use unbound_theme::{AcrylicPreset, SurfaceOverride, SurfaceStyle, ThemeKind, Token};
use unbound_widgets::{CardDesc, SurfaceChrome};

const CARD_KEY: u64 = 1001;
const LOCKED_CARD_KEY: u64 = 1002;
const PANEL_KEY: u64 = 1003;
const OVERLAY_KEY: u64 = 1004;

struct SurfaceTestApp {
    include_panel: bool,
    include_overlay: bool,
}

impl Application for SurfaceTestApp {
    type State = ();

    fn init(&mut self, _ctx: &mut unbound_app::AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut unbound_app::AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, view: &mut unbound_app::ViewBuilder) {
        view.column(10, |col| {
            col.card(
                CARD_KEY,
                CardDesc::new(Rect::new(0.0, 0.0, 280.0, 100.0)).elevated(2),
                |_| {},
            );
            col.card(
                LOCKED_CARD_KEY,
                CardDesc::new(Rect::new(0.0, 0.0, 280.0, 100.0))
                    .elevated(2)
                    .with_surface_override(SurfaceOverride::Style(SurfaceStyle::Solid)),
                |_| {},
            );
            if self.include_panel {
                let desc = RawNodeDesc::container()
                    .width(Dim::px(240.0))
                    .height(Dim::px(300.0));
                col.widget(
                    PANEL_KEY,
                    desc,
                    WidgetSpec::SurfaceChrome(
                        SurfaceChrome::panel(Rect::ZERO, 200)
                            .with_node(PANEL_KEY)
                            .with_shadow(8.0),
                    ),
                );
            }
            if self.include_overlay {
                let desc = RawNodeDesc::container()
                    .width(Dim::px(220.0))
                    .height(Dim::px(140.0));
                col.widget(
                    OVERLAY_KEY,
                    desc,
                    WidgetSpec::SurfaceChrome(
                        SurfaceChrome::overlay(Rect::ZERO, 1000)
                            .with_node(OVERLAY_KEY)
                            .with_shadow(12.0),
                    ),
                );
            }
        });
    }
}

fn node_primitives(
    rt: &AppRuntime<SurfaceTestApp>,
    key: u64,
) -> &[unbound_gpu::data::GpuPrimitiveInstance] {
    let scene = rt.scene();
    let &(start, end) = scene
        .node_spans
        .get(&key)
        .unwrap_or_else(|| panic!("missing node span for key {key}"));
    &scene.primitives[start as usize..end as usize]
}

#[test]
fn card_desc_follows_all_four_surface_styles_with_zero_blur_pass() {
    let mut rt = AppRuntime::new(
        SurfaceTestApp {
            include_panel: false,
            include_overlay: false,
        },
        Vec2::new(800.0, 600.0),
    );

    // 1. Acrylic: Card 透明度由 CARD_BG* 令牌独占（ADR-0128 图元 opacity == 1.0，无 FLYOUT_STROKE 顶高光），且 0 常驻模糊 Pass
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.frame(0.016);
    assert!(rt.scene().backdrops.is_empty());
    let acrylic_prims = node_primitives(&rt, CARD_KEY);
    assert_eq!(acrylic_prims.len(), 1);
    assert_eq!(acrylic_prims[0].opacity(), 1.0);
    assert_ne!(acrylic_prims[0].shadow_blur, 0);

    // 2. Solid: 全不透明实色 + 海拔阴影 + 0 模糊
    rt.context_mut().set_surface_style(SurfaceStyle::Solid);
    rt.frame(0.016);
    assert!(rt.scene().backdrops.is_empty());
    let solid_prims = node_primitives(&rt, CARD_KEY);
    assert_eq!(solid_prims.len(), 1);
    assert_eq!(solid_prims[0].opacity(), 1.0);
    assert_ne!(solid_prims[0].shadow_blur, 0);

    // 3. Translucent: 透明度由 CARD_BG* 令牌独占（图元 opacity == 1.0）+ 0 模糊
    rt.context_mut()
        .set_surface_style(SurfaceStyle::Translucent);
    rt.frame(0.016);
    assert!(rt.scene().backdrops.is_empty());
    let translucent_prims = node_primitives(&rt, CARD_KEY);
    assert_eq!(translucent_prims.len(), 1);
    assert_eq!(translucent_prims[0].opacity(), 1.0);
    assert_ne!(translucent_prims[0].shadow_blur, 0);

    // 4. Flat: 全不透明实色 + 阴影归零 + 0 模糊
    rt.context_mut().set_surface_style(SurfaceStyle::Flat);
    rt.frame(0.016);
    assert!(rt.scene().backdrops.is_empty());
    let flat_prims = node_primitives(&rt, CARD_KEY);
    assert_eq!(flat_prims.len(), 1);
    assert_eq!(flat_prims[0].opacity(), 1.0);
    assert_eq!(flat_prims[0].shadow_blur, 0);
}

#[test]
fn acrylic_panel_and_overlay_emit_backdrops_and_degrade_without_mutating_style() {
    let mut rt = AppRuntime::new(
        SurfaceTestApp {
            include_panel: true,
            include_overlay: true,
        },
        Vec2::new(800.0, 600.0),
    );

    // Acrylic 下 Panel 与 Overlay 各自产出对应模糊请求，Card 不产出
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.frame(0.016);
    let backdrops = &rt.scene().backdrops;
    assert_eq!(backdrops.len(), 2);
    assert!(
        backdrops
            .iter()
            .any(|b| b.node == PANEL_KEY && b.preset == AcrylicPreset::Pane)
    );
    assert!(
        backdrops
            .iter()
            .any(|b| b.node == OVERLAY_KEY && b.preset == AcrylicPreset::Transient)
    );
    assert!(!backdrops.iter().any(|b| b.node == CARD_KEY));

    // 系统关闭透明效果：无损回退 Solid 纯色，0 模糊请求，且不篡改用户保存的 surface_style
    rt.context_mut().set_transparency_enabled(false);
    rt.frame(0.016);
    assert_eq!(rt.context().surface_style(), SurfaceStyle::Acrylic);
    assert!(rt.scene().backdrops.is_empty());
    assert_eq!(node_primitives(&rt, CARD_KEY)[0].opacity(), 1.0);
    assert_eq!(node_primitives(&rt, PANEL_KEY)[0].opacity(), 1.0);
    assert_eq!(node_primitives(&rt, OVERLAY_KEY)[0].opacity(), 1.0);

    // 重新开启系统透明效果：自动恢复 Acrylic 模糊与透底
    rt.context_mut().set_transparency_enabled(true);
    rt.frame(0.016);
    assert_eq!(rt.scene().backdrops.len(), 2);

    // 切换高对比度主题：无损回退 Solid 纯色且不改写 surface_style
    rt.set_theme(ThemeKind::HighContrast);
    rt.frame(0.016);
    assert_eq!(rt.context().surface_style(), SurfaceStyle::Acrylic);
    assert!(rt.scene().backdrops.is_empty());
    assert_eq!(node_primitives(&rt, OVERLAY_KEY)[0].opacity(), 1.0);
}

#[test]
fn surface_override_locks_card_against_global_style_switches() {
    let mut rt = AppRuntime::new(
        SurfaceTestApp {
            include_panel: false,
            include_overlay: false,
        },
        Vec2::new(800.0, 600.0),
    );

    for style in SurfaceStyle::ALL {
        rt.context_mut().set_surface_style(style);
        rt.frame(0.016);
        let locked = node_primitives(&rt, LOCKED_CARD_KEY);
        assert_eq!(locked.len(), 1);
        assert_eq!(locked[0].opacity(), 1.0);
        assert_ne!(locked[0].shadow_blur, 0);
    }

    // 确认风格覆写对浮层生效且仍受高对比度无障碍闸门约束
    let resolved_translucent = SurfaceChrome::overlay(Rect::new(0.0, 0.0, 120.0, 60.0), 100)
        .with_override(SurfaceOverride::Style(SurfaceStyle::Translucent))
        .resolve(rt.context().surface_context());
    assert!(resolved_translucent.backdrop.is_none());
    assert_eq!(
        resolved_translucent.recipe.top_highlight_token,
        Token::SURFACE_TOP_HIGHLIGHT
    );

    rt.set_theme(ThemeKind::HighContrast);
    let resolved_hc = SurfaceChrome::overlay(Rect::new(0.0, 0.0, 120.0, 60.0), 100)
        .with_override(SurfaceOverride::Style(SurfaceStyle::Acrylic))
        .resolve(rt.context().surface_context());
    assert!(resolved_hc.backdrop.is_none());
    assert_eq!(resolved_hc.recipe.fill_opacity, 1.0);
    assert_eq!(resolved_hc.recipe.top_highlight_token, Token::NONE);
}
