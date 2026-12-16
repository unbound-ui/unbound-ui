//! `Card` 流内卡片与 `Panel` 结构面板容器的 `SurfaceChrome` 迁移 L2 契约测试（ADR-0085 / #1059）。

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::{AppEvent, AppRuntime, Application, EventOutcome};
use unbound_icons::FluentIcon;
use unbound_math::{Rect, Vec2};
use unbound_theme::{
    AcrylicPreset, SurfaceOverride, SurfaceRecipe, SurfaceStyle, ThemeKind, Token,
};
use unbound_widgets::{
    FeatureCardDesc, NavigationViewDesc, NavigationViewItem, NavigationViewMenuItem,
    NavigationViewPaneDisplayMode, SettingsCardDesc, SettingsExpanderDesc, SettingsExpanderItem,
    WorkspacePaneFrameWidget,
};

const SETTINGS_CARD_KEY: u64 = 2001;
const SETTINGS_EXPANDER_KEY: u64 = 2002;
const FEATURE_CARD_KEY: u64 = 2003;
const LOCKED_SOLID_CARD_KEY: u64 = 2004;
const FLOATING_BLUR_CARD_KEY: u64 = 2005;
const NAV_VIEW_DOCKED_KEY: u64 = 2006;
const NAV_VIEW_OVERLAY_KEY: u64 = 2008;
const WORKSPACE_PANE_KEY: u64 = 2007;

struct CardPanelContractApp {
    include_panels: bool,
    include_override_cards: bool,
}

impl Application for CardPanelContractApp {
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
        view.column(2000, |col| {
            col.add(
                SETTINGS_CARD_KEY,
                SettingsCardDesc::labeled("Appearance")
                    .with_description("Choose global surface material"),
            );
            col.add(
                SETTINGS_EXPANDER_KEY,
                SettingsExpanderDesc::labeled("Graphics")
                    .expanded(true)
                    .with_items(vec![
                        SettingsExpanderItem::new("VSync").with_action_label("On"),
                    ]),
            );
            col.feature_card(
                FEATURE_CARD_KEY,
                FeatureCardDesc::new("Canvas", "In-flow card surface", FluentIcon::Sparkles),
            );

            if self.include_override_cards {
                col.feature_card(
                    LOCKED_SOLID_CARD_KEY,
                    FeatureCardDesc::new("HUD", "Locked solid card", FluentIcon::Sparkles)
                        .with_surface_override(SurfaceOverride::Style(SurfaceStyle::Solid)),
                );
                let floating_recipe = SurfaceRecipe {
                    fill_token: Token::CARD_BG,
                    fill_opacity: 0.72,
                    border_token: Token::FLYOUT_STROKE,
                    border_width: 1.0,
                    top_highlight_token: Token::NONE,
                    shadow_scale: 1.0,
                    acrylic_preset: Some(AcrylicPreset::Pane),
                    blur_radius: Some(AcrylicPreset::Pane.default_blur()),
                };
                col.feature_card(
                    FLOATING_BLUR_CARD_KEY,
                    FeatureCardDesc::new("Floating", "Canvas overlay card", FluentIcon::Sparkles)
                        .with_surface_override(SurfaceOverride::Recipe(floating_recipe)),
                );
            }

            if self.include_panels {
                let nav_layout = RawNodeDesc::container()
                    .width(Dim::px(640.0))
                    .height(Dim::px(240.0));
                col.add_with_layout(
                    NAV_VIEW_DOCKED_KEY,
                    nav_layout,
                    NavigationViewDesc::new(
                        Rect::new(0.0, 0.0, 640.0, 240.0),
                        vec![
                            NavigationViewMenuItem::item(NavigationViewItem::new(1, "Home")),
                            NavigationViewMenuItem::item(NavigationViewItem::new(2, "Library")),
                        ],
                    )
                    .pane_display_mode(NavigationViewPaneDisplayMode::Left),
                );

                let nav_overlay_layout = RawNodeDesc::container()
                    .width(Dim::px(640.0))
                    .height(Dim::px(240.0));
                col.add_with_layout(
                    NAV_VIEW_OVERLAY_KEY,
                    nav_overlay_layout,
                    NavigationViewDesc::new(
                        Rect::new(0.0, 0.0, 640.0, 240.0),
                        vec![
                            NavigationViewMenuItem::item(NavigationViewItem::new(1, "Home")),
                            NavigationViewMenuItem::item(NavigationViewItem::new(2, "Library")),
                        ],
                    )
                    .pane_display_mode(NavigationViewPaneDisplayMode::LeftCompact)
                    .is_pane_open(true),
                );

                let pane_layout = RawNodeDesc::container()
                    .width(Dim::px(320.0))
                    .height(Dim::px(180.0));
                col.add_with_layout(
                    WORKSPACE_PANE_KEY,
                    pane_layout,
                    WorkspacePaneFrameWidget::new(0, true).with_split(true),
                );
            }
        });
    }
}

fn node_primitives(
    rt: &AppRuntime<CardPanelContractApp>,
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
fn card_widgets_emit_zero_blur_in_acrylic_and_follow_all_surface_styles() {
    let mut rt = AppRuntime::new(
        CardPanelContractApp {
            include_panels: false,
            include_override_cards: false,
        },
        Vec2::new(960.0, 720.0),
    );

    // 1. Acrylic：所有流内 Card 保持 0 常驻模糊 Pass + 透明度由 CARD_BG* 令牌独占（ADR-0128 图元 opacity == 1.0，无 FLYOUT_STROKE 顶高光）
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.frame(0.016);
    assert!(rt.scene().backdrops.is_empty());
    for key in [SETTINGS_CARD_KEY, SETTINGS_EXPANDER_KEY, FEATURE_CARD_KEY] {
        let prims = node_primitives(&rt, key);
        assert!(!prims.is_empty());
        assert_eq!(prims[0].opacity(), 1.0);
        assert!(
            prims
                .iter()
                .all(|p| p.fill_token_or_uv != u32::from(Token::FLYOUT_STROKE.raw()))
        );
    }
    assert_ne!(node_primitives(&rt, FEATURE_CARD_KEY)[0].shadow_blur, 0);

    // 2. Solid：全不透明实色 + 保留海拔阴影 + 0 模糊
    rt.context_mut().set_surface_style(SurfaceStyle::Solid);
    rt.frame(0.016);
    assert!(rt.scene().backdrops.is_empty());
    for key in [SETTINGS_CARD_KEY, SETTINGS_EXPANDER_KEY, FEATURE_CARD_KEY] {
        assert_eq!(node_primitives(&rt, key)[0].opacity(), 1.0);
    }
    assert_ne!(node_primitives(&rt, FEATURE_CARD_KEY)[0].shadow_blur, 0);

    // 3. Translucent：透明度由 CARD_BG* 令牌独占（图元 opacity == 1.0）+ 0 模糊
    rt.context_mut()
        .set_surface_style(SurfaceStyle::Translucent);
    rt.frame(0.016);
    assert!(rt.scene().backdrops.is_empty());
    for key in [SETTINGS_CARD_KEY, SETTINGS_EXPANDER_KEY, FEATURE_CARD_KEY] {
        assert_eq!(node_primitives(&rt, key)[0].opacity(), 1.0);
    }

    // 4. Flat：全不透明实色 + 海拔阴影归零 + 0 模糊
    rt.context_mut().set_surface_style(SurfaceStyle::Flat);
    rt.frame(0.016);
    assert!(rt.scene().backdrops.is_empty());
    for key in [SETTINGS_CARD_KEY, SETTINGS_EXPANDER_KEY, FEATURE_CARD_KEY] {
        let prims = node_primitives(&rt, key);
        assert_eq!(prims[0].opacity(), 1.0);
        assert_eq!(prims[0].shadow_blur, 0);
    }
}

#[test]
fn panel_widgets_emit_pane_blur_in_acrylic_and_degrade_without_mutating_style() {
    let mut rt = AppRuntime::new(
        CardPanelContractApp {
            include_panels: true,
            include_override_cards: false,
        },
        Vec2::new(960.0, 960.0),
    );

    // Acrylic：常驻 Left 侧栏保持透明（0 模糊）以透出窗口级 Mica；
    // NavigationView Overlay 浮层与 WorkspacePaneFrameWidget 产出 Pane 档亚克力模糊，Card 仍为 0 模糊
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.frame(0.016);
    let backdrops = &rt.scene().backdrops;
    assert_eq!(backdrops.len(), 2);
    assert!(!backdrops.iter().any(|b| b.node == NAV_VIEW_DOCKED_KEY));
    assert_eq!(
        node_primitives(&rt, NAV_VIEW_DOCKED_KEY)[0].fill_token_or_uv,
        u32::from(Token::NONE.raw())
    );
    assert!(
        backdrops
            .iter()
            .any(|b| b.node == NAV_VIEW_OVERLAY_KEY && b.preset == AcrylicPreset::Pane)
    );
    assert!(
        backdrops
            .iter()
            .any(|b| b.node == WORKSPACE_PANE_KEY && b.preset == AcrylicPreset::Pane)
    );
    assert!(!backdrops.iter().any(|b| b.node == SETTINGS_CARD_KEY));
    assert!(!backdrops.iter().any(|b| b.node == FEATURE_CARD_KEY));

    // 系统关闭透明效果：所有面板无损降级为不透明纯色且不改写用户保存的 surface_style
    rt.context_mut().set_transparency_enabled(false);
    rt.frame(0.016);
    assert_eq!(rt.context().surface_style(), SurfaceStyle::Acrylic);
    assert!(rt.scene().backdrops.is_empty());
    assert_eq!(node_primitives(&rt, NAV_VIEW_OVERLAY_KEY)[0].opacity(), 1.0);
    assert_eq!(node_primitives(&rt, WORKSPACE_PANE_KEY)[0].opacity(), 1.0);

    // 恢复系统透明效果：自动恢复 2 处 Pane 模糊
    rt.context_mut().set_transparency_enabled(true);
    rt.frame(0.016);
    assert_eq!(rt.scene().backdrops.len(), 2);

    // 高对比度主题：无损回退 Solid 纯色且不改写 surface_style
    rt.set_theme(ThemeKind::HighContrast);
    rt.frame(0.016);
    assert_eq!(rt.context().surface_style(), SurfaceStyle::Acrylic);
    assert!(rt.scene().backdrops.is_empty());
    assert_eq!(node_primitives(&rt, NAV_VIEW_OVERLAY_KEY)[0].opacity(), 1.0);
    assert_eq!(node_primitives(&rt, WORKSPACE_PANE_KEY)[0].opacity(), 1.0);
}

#[test]
fn special_cards_honor_surface_override_to_lock_solid_or_enable_blur() {
    let mut rt = AppRuntime::new(
        CardPanelContractApp {
            include_panels: false,
            include_override_cards: true,
        },
        Vec2::new(960.0, 720.0),
    );

    for style in SurfaceStyle::ALL {
        rt.context_mut().set_surface_style(style);
        rt.frame(0.016);

        // 锁定纯色的卡片在任何全局风格下均为全不透明且不触发模糊
        let locked = node_primitives(&rt, LOCKED_SOLID_CARD_KEY);
        assert_eq!(locked[0].opacity(), 1.0);
        assert_ne!(locked[0].shadow_blur, 0);
        assert!(
            !rt.scene()
                .backdrops
                .iter()
                .any(|b| b.node == LOCKED_SOLID_CARD_KEY)
        );

        // 显式通过 SurfaceOverride::Recipe 启用模糊的悬浮卡片恒产出 Pane 模糊请求
        assert!(
            rt.scene()
                .backdrops
                .iter()
                .any(|b| b.node == FLOATING_BLUR_CARD_KEY && b.preset == AcrylicPreset::Pane)
        );
    }
}
