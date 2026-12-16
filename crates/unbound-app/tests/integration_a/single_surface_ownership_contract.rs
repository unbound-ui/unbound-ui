//! 单一底板所有权（ADR-0132）与跨仓帧级同色背景重叠门禁集成契约测试。
//!
//! 覆盖工单 #1874 的四大核心验收契约：
//! 1. 单窗格 `depth == 0` 下 `WorkspacePaneFrameWidget` 跳过全幅面板底板且零 `AcrylicPreset::Pane` 模糊；
//!    分屏态或 `depth > 0` 嵌套态正常发射语义底板与 1px 结构边；
//! 2. 非 Mica / `Solid` 模式下窗口清屏 `clear_alpha == 1.0` 且 `Token::SURFACE` 不透明非纯黑，
//!    配合 `TitleBarChrome` 透明态不出现透黑条带；
//! 3. 跨仓可复用的 `assert_frame_no_same_color_surface_overlap` 在标准单窗格工作区组合场景
//!    （深/浅双主题）下零误报通过；
//! 4. 故意叠压双层同色 `Token::WORKSPACE_SURFACE` 时，门禁精确检出违例节点键与重叠比例。

use unbound_abi::{Dim, Edges, RawNodeDesc};
use unbound_app::appearance::{AppearanceCaps, WindowAppearance};
use unbound_app::testing::{
    SurfaceOverlapConfig, assert_frame_no_same_color_surface_overlap, check_frame_surface_overlaps,
    check_frame_surface_overlaps_with_config,
};
use unbound_app::{AppEvent, AppRuntime, Application, EventOutcome};
use unbound_icons::FluentIcon;
use unbound_math::Vec2;
use unbound_platform::WindowBackdropMaterial;
use unbound_theme::{AcrylicPreset, SurfaceStyle, ThemeKind, ThemeLut, ThemeSet, Token};
use unbound_widgets::{
    FeatureCardDesc, SettingsCardDesc, TitleBarChrome, TitleBarDesc, WorkspacePaneFrameWidget,
};

const ROOT_KEY: u64 = 0x1874_0001;
const TITLE_BAR_KEY: u64 = 0x1874_0002;
const PANE_FRAME_KEY: u64 = 0x1874_0003;
const OUTER_WORKSPACE_KEY: u64 = 0x1874_0004;
const INNER_WORKSPACE_KEY: u64 = 0x1874_0005;
const SETTINGS_CARD_KEY: u64 = 0x1874_0006;
const SCROLL_VIEWER_KEY: u64 = 0x1874_0007;

struct SingleSurfaceSceneApp {
    pane_depth: usize,
    pane_split: bool,
    duplicate_workspace_bg: bool,
    backdrop_active: bool,
}

impl Application for SingleSurfaceSceneApp {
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
        let theme = view.ctx.theme;
        let lut = ThemeLut::from_palette(ThemeSet::default_set().palette(theme));
        let title_desc = TitleBarDesc::new("Unbound Single Surface");

        let root_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        view.container(ROOT_KEY, root_desc, |root| {
            let title_layout = RawNodeDesc::container()
                .width(Dim::percent(100.0))
                .height(Dim::px(title_desc.height));
            root.add_with_layout(
                TITLE_BAR_KEY,
                title_layout,
                TitleBarChrome::from_desc_with_backdrop(&title_desc, true, self.backdrop_active)
                    .with_theme_lut(&lut),
            );

            let outer_fill = if self.duplicate_workspace_bg {
                Token::WORKSPACE_SURFACE.raw()
            } else {
                Token::SURFACE.raw()
            };
            let workspace_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .flex_grow(1.0)
                .fill(outer_fill);
            root.container(OUTER_WORKSPACE_KEY, workspace_desc, |ws| {
                let frame_desc = RawNodeDesc::container()
                    .absolute()
                    .inset(Edges::all(0.0))
                    .width(Dim::percent(100.0))
                    .height(Dim::percent(100.0));
                ws.add_with_layout(
                    PANE_FRAME_KEY,
                    frame_desc,
                    WorkspacePaneFrameWidget::new(self.pane_depth, true)
                        .with_split(self.pane_split),
                );

                let inner_desc = if self.duplicate_workspace_bg {
                    RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .flex_grow(1.0)
                        .padding(Edges::all(16.0))
                        .gap(12.0)
                        .fill(Token::WORKSPACE_SURFACE.raw())
                } else {
                    RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .flex_grow(1.0)
                        .padding(Edges::all(16.0))
                        .gap(12.0)
                };
                ws.container(INNER_WORKSPACE_KEY, inner_desc, |inner| {
                    inner.add(
                        SETTINGS_CARD_KEY,
                        SettingsCardDesc::labeled("Single Surface")
                            .with_description("Owner draws once"),
                    );
                    inner.add(
                        SCROLL_VIEWER_KEY,
                        FeatureCardDesc::new(
                            "Surface Card",
                            "Distinct semantic elevation",
                            FluentIcon::Home,
                        ),
                    );
                });
            });
        });
    }
}

#[test]
fn single_pane_depth_zero_emits_zero_pane_blur_while_split_and_nested_emit_panel() {
    // 1. 单窗格 depth == 0：Acrylic 下 0 个 Pane 模糊，不发射冗余全幅底板。
    let mut single_rt = AppRuntime::new(
        SingleSurfaceSceneApp {
            pane_depth: 0,
            pane_split: false,
            duplicate_workspace_bg: false,
            backdrop_active: false,
        },
        Vec2::new(1024.0, 720.0),
    );
    single_rt
        .context_mut()
        .set_surface_style(SurfaceStyle::Acrylic);
    single_rt.frame(0.016);
    assert!(
        single_rt.scene().backdrops.is_empty(),
        "single-pane depth=0 must not trigger AcrylicPreset::Pane blur"
    );

    // 2. 多窗格分屏 depth == 0：正常发射 Pane 档亚克力模糊。
    let mut split_rt = AppRuntime::new(
        SingleSurfaceSceneApp {
            pane_depth: 0,
            pane_split: true,
            duplicate_workspace_bg: false,
            backdrop_active: false,
        },
        Vec2::new(1024.0, 720.0),
    );
    split_rt
        .context_mut()
        .set_surface_style(SurfaceStyle::Acrylic);
    split_rt.frame(0.016);
    assert!(
        split_rt
            .scene()
            .backdrops
            .iter()
            .any(|b| b.node == PANE_FRAME_KEY && b.preset == AcrylicPreset::Pane),
        "split workspace pane must emit AcrylicPreset::Pane backdrop"
    );

    // 3. 嵌套窗格 depth == 1：正常发射 Pane 档亚克力模糊。
    let mut nested_rt = AppRuntime::new(
        SingleSurfaceSceneApp {
            pane_depth: 1,
            pane_split: false,
            duplicate_workspace_bg: false,
            backdrop_active: false,
        },
        Vec2::new(1024.0, 720.0),
    );
    nested_rt
        .context_mut()
        .set_surface_style(SurfaceStyle::Acrylic);
    nested_rt.frame(0.016);
    assert!(
        nested_rt
            .scene()
            .backdrops
            .iter()
            .any(|b| b.node == PANE_FRAME_KEY && b.preset == AcrylicPreset::Pane),
        "nested depth>0 workspace pane must emit AcrylicPreset::Pane backdrop"
    );
}

#[test]
fn non_mica_solid_mode_clears_with_opaque_surface_and_titlebar_never_shows_black() {
    let caps = AppearanceCaps::new(Some(22621), true, true);
    let theme_set = ThemeSet::default_set();

    for theme in [ThemeKind::Dark, ThemeKind::Light, ThemeKind::HighContrast] {
        let mut appearance = WindowAppearance::new();
        let _ = appearance.set(Some(WindowBackdropMaterial::None), caps, theme);
        assert_eq!(
            appearance.applied_clear_alpha(),
            1.0,
            "non-Mica mode must keep clear_alpha = 1.0 for {theme:?}"
        );

        let palette = theme_set.palette(theme);
        let surface = palette.color(Token::SURFACE);
        assert!(
            (surface.a - 1.0).abs() < 1e-4,
            "Token::SURFACE must be fully opaque for hardware clear in {theme:?}"
        );
        if theme != ThemeKind::HighContrast {
            assert!(
                surface.r > 0.005 || surface.g > 0.005 || surface.b > 0.005,
                "Token::SURFACE in {theme:?} must not be pitch black"
            );
        }

        let mut rt = AppRuntime::new(
            SingleSurfaceSceneApp {
                pane_depth: 0,
                pane_split: false,
                duplicate_workspace_bg: false,
                backdrop_active: false,
            },
            Vec2::new(1024.0, 720.0),
        );
        rt.set_theme(theme);
        rt.context_mut().set_surface_style(SurfaceStyle::Solid);
        rt.frame(0.016);

        assert_eq!(rt.clear_alpha(), 1.0);
        let &(start, end) = rt
            .scene()
            .node_spans
            .get(&TITLE_BAR_KEY)
            .expect("title bar node span must exist");
        let title_prims = &rt.scene().primitives[start as usize..end as usize];
        assert!(!title_prims.is_empty());
        let expected_token = if palette.color(Token::HEADER_BG).a <= 0.001 {
            Token::NONE
        } else {
            Token::HEADER_BG
        };
        assert_eq!(
            title_prims[0].fill_token_or_uv,
            u32::from(expected_token.raw()),
            "TitleBarChrome in {theme:?} non-Mica mode must align with HEADER_BG transparency"
        );
    }
}

#[test]
fn frame_overlap_gate_passes_clean_single_surface_scene_and_catches_duplicate_workspace_bg() {
    // 1. 标准单一底板场景：深色与浅色主题均零同色叠压。
    for theme in [ThemeKind::Dark, ThemeKind::Light] {
        let mut clean_rt = AppRuntime::new(
            SingleSurfaceSceneApp {
                pane_depth: 0,
                pane_split: false,
                duplicate_workspace_bg: false,
                backdrop_active: false,
            },
            Vec2::new(1024.0, 720.0),
        );
        clean_rt.set_theme(theme);
        clean_rt
            .context_mut()
            .set_surface_style(SurfaceStyle::Solid);
        clean_rt.frame(0.016);
        assert_frame_no_same_color_surface_overlap(&clean_rt);
    }

    // 2. 注入双层同色 WORKSPACE_SURFACE：门禁必须精准拦截并定位内外两层节点键。
    let mut dirty_rt = AppRuntime::new(
        SingleSurfaceSceneApp {
            pane_depth: 0,
            pane_split: false,
            duplicate_workspace_bg: true,
            backdrop_active: false,
        },
        Vec2::new(1024.0, 720.0),
    );
    dirty_rt.set_theme(ThemeKind::Dark);
    dirty_rt
        .context_mut()
        .set_surface_style(SurfaceStyle::Solid);
    dirty_rt.frame(0.016);

    let report = check_frame_surface_overlaps(&dirty_rt);
    assert!(
        !report.is_clean(),
        "duplicate WORKSPACE_SURFACE containers must be caught by overlap gate"
    );
    let hit = report
        .overlaps
        .iter()
        .find(|o| {
            o.lower_node_key.is_some()
                && o.upper_node_key.is_some()
                && o.lower_node_key != o.upper_node_key
                && o.lower_token == Some(Token::WORKSPACE_SURFACE)
                && o.upper_token == Some(Token::WORKSPACE_SURFACE)
                && (o.overlap_ratio - 1.0).abs() < 1e-3
        })
        .unwrap_or_else(|| {
            panic!(
                "expected full-area WORKSPACE_SURFACE overlap between outer and inner containers, got: {}",
                report.summary()
            )
        });

    // 3. 显式豁免节点键后应放行。
    let upper_key = hit.upper_node_key.expect("upper node key must exist");
    let exempted = check_frame_surface_overlaps_with_config(
        &dirty_rt,
        &SurfaceOverlapConfig::default().with_ignored_nodes([upper_key]),
    );
    assert!(
        exempted.is_clean(),
        "exempted node should be skipped, got: {}",
        exempted.summary()
    );
}
