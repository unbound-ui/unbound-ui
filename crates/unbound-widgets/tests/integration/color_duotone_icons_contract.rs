//! 彩色与双色图标系统（Spec #1151 / PR #1158）边界与跨控件回归测试套件。
//!
//! 仅依赖公开 API，重点守卫以下四类高风险边界：
//! 1. 高对比度全链路边界：`FluentColorIcon` + `Disabled` + `HighContrast` 叠加态、
//!    `Layered` 内嵌外部 `Svg(Multicolor)` 叠加 `HighContrast` / `Disabled` 组合态、
//!    以及 `HighContrast` 切回常规主题后的原彩恢复与缓存命中；
//! 2. `direct_color` 分层保护边界：`FluentColorIcon`、`DuotonePreset`、`Layered` 前景/辅助层、
//!    3 语义槽 `SemanticTokens` SVG 与非法/空 SVG 的安全回退；
//! 3. 滤波模式边界：`IconFilterMode::Auto`（`transform_idx == 0` vs `!= 0`）与显式
//!    `Nearest` / `Bilinear` 覆写跨 `FluentColorIcon`、外部 `Svg(Multicolor)` 与 `Layered`；
//! 4. 跨控件回归：10 个核心控件在启用/禁用与高对比度切换/恢复下的确定性输出与图元数恒定。

use unbound_gpu::data::{ExternalTextureFilter, PrimFlags, PrimType};
use unbound_icons::{
    DuotonePreset, FluentColorIcon, FluentIcon, IconAtlas, IconFilterMode, IconLayer,
    IconLayerColor, IconLayerSource, IconRenderOptions, IconSource, IconVariant, LayeredIconSource,
    SvgIconSource,
};
use unbound_math::Rect;
use unbound_math::color::Color;
use unbound_text::{GlyphCache, TextEngine};
use unbound_theme::Token;
use unbound_widgets::alert::{AlertDesc, Severity, emit_alert};
use unbound_widgets::app_bar::{
    AppBarButtonDesc, AppBarToggleButtonDesc, emit_app_bar_button, emit_app_bar_toggle_button,
};
use unbound_widgets::breadcrumb::{BreadcrumbDesc, BreadcrumbTokens, Crumb, emit_crumb};
use unbound_widgets::drop_down_button::{
    DropDownButtonDesc, DropDownButtonState, emit_drop_down_button,
};
use unbound_widgets::navigation_view::{
    NavigationViewDesc, NavigationViewItem, NavigationViewMenuItem, NavigationViewPaneDisplayMode,
    NavigationViewState, emit_navigation_view,
};
use unbound_widgets::split_button::{SplitButtonDesc, SplitButtonState, emit_split_button};
use unbound_widgets::toast::{ToastEntry, emit_toast};
use unbound_widgets::toggle_button::{ToggleButtonDesc, ToggleButtonState, emit_toggle_button};
use unbound_widgets::toolbar::{
    ToolbarDesc, ToolbarItem, ToolbarState, ToolbarTokens, emit_toolbar_item,
};
use unbound_widgets::{
    ControlState, IconDrawCommand, IconEmitContext, PointerPhase, TextCtx, UiWidget,
    VerticalTabStripWidget, WINUI_DISABLED_OPACITY, WidgetIcon, WorkspaceTabVisualItem,
};

const MULTICOLOR_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><circle cx="10" cy="10" r="8" fill="#ff6a00"/><rect x="6" y="6" width="8" height="8" fill="#0078d4"/></svg>"##;

const TRI_SLOT_SEMANTIC_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">
    <g fill="currentColor">
        <rect x="2" y="2" width="16" height="4"/>
        <circle cx="10" cy="10" r="3" style="fill: var(--accent-color)"/>
    </g>
    <rect x="4" y="15" width="12" height="3" fill="var(--secondary-color)"/>
</svg>"#;

fn direct_rgba_flag_mask() -> u32 {
    u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16
}

fn control_state(disabled: bool) -> ControlState {
    ControlState {
        phase: PointerPhase::Idle,
        focused: false,
        focus_visible: false,
        disabled,
        selected: false,
    }
}

#[test]
fn fluent_color_disabled_high_contrast_and_restore_roundtrip() {
    let rect = Rect::new(0.0, 0.0, 24.0, 24.0);
    let source = IconSource::fluent_color(FluentColorIcon::Settings);
    let mut atlas = IconAtlas::new();

    // 1. 常规主题 + 启用态 -> PrimType::Image，Token::NONE，不透明度 1.0。
    atlas.begin_frame(1);
    let mut prims = Vec::new();
    let mut payloads = Vec::new();
    IconEmitContext::new(&mut atlas, 1.0).emit_icon(
        &source,
        rect,
        IconRenderOptions::new(Token::ACCENT),
        &mut prims,
        &mut payloads,
    );
    assert_eq!(prims.len(), 1);
    assert_eq!(prims[0].prim_type(), PrimType::Image);
    assert_eq!(prims[0].fill_token_or_uv, Token::NONE.index() as u32);
    assert!((prims[0].opacity() - 1.0).abs() < 0.02);
    assert_eq!(atlas.stats().rgba8_entries, 1);
    assert_eq!(atlas.stats().r8_entries, 0);

    // 2. 常规主题 + 禁用态 -> 保持 PrimType::Image，仅应用 WINUI_DISABLED_OPACITY。
    atlas.begin_frame(2);
    prims.clear();
    payloads.clear();
    IconEmitContext::new(&mut atlas, 1.0).emit_icon(
        &source,
        rect,
        IconRenderOptions::new(Token::ACCENT).with_disabled(true),
        &mut prims,
        &mut payloads,
    );
    assert_eq!(prims.len(), 1);
    assert_eq!(prims[0].prim_type(), PrimType::Image);
    assert_eq!(prims[0].fill_token_or_uv, Token::NONE.index() as u32);
    assert!(
        (prims[0].opacity() - WINUI_DISABLED_OPACITY).abs() < 0.02,
        "disabled FluentColorIcon in normal mode must apply WINUI_DISABLED_OPACITY, got {}",
        prims[0].opacity()
    );

    // 3. 高对比度 + 启用态 -> 降级为 R8 PrimType::Glyph + Token::TEXT_PRIMARY + opacity 1.0。
    atlas.begin_frame(3);
    prims.clear();
    payloads.clear();
    IconEmitContext::new(&mut atlas, 1.0)
        .with_high_contrast(true)
        .emit_icon(
            &source,
            rect,
            IconRenderOptions::new(Token::ACCENT),
            &mut prims,
            &mut payloads,
        );
    assert_eq!(prims.len(), 1);
    assert_eq!(prims[0].prim_type(), PrimType::Glyph);
    assert_eq!(
        prims[0].fill_token_or_uv,
        Token::TEXT_PRIMARY.index() as u32
    );
    assert!((prims[0].opacity() - 1.0).abs() < 0.02);
    assert_eq!(atlas.stats().r8_entries, 1);

    // 4. 高对比度 + 禁用态叠加 -> R8 PrimType::Glyph + Token::TEXT_DISABLED，且绝不叠加双重透明度衰减。
    atlas.begin_frame(4);
    prims.clear();
    payloads.clear();
    IconEmitContext::new(&mut atlas, 1.0)
        .with_high_contrast(true)
        .emit_icon(
            &source,
            rect,
            IconRenderOptions::new(Token::ACCENT).with_disabled(true),
            &mut prims,
            &mut payloads,
        );
    assert_eq!(prims.len(), 1);
    assert_eq!(prims[0].prim_type(), PrimType::Glyph);
    assert_eq!(
        prims[0].fill_token_or_uv,
        Token::TEXT_DISABLED.index() as u32
    );
    assert!(
        (prims[0].opacity() - 1.0).abs() < 0.02,
        "high-contrast disabled glyph must use Token::TEXT_DISABLED without double opacity attenuation, got {}",
        prims[0].opacity()
    );

    // 5. 高对比度切回常规主题 -> 恢复原彩 PrimType::Image 且直接命中首次 RGBA8 缓存（零新增光栅化）。
    let rasterizations_before_restore = atlas.stats().rasterizations;
    let hits_before_restore = atlas.stats().cache_hits;
    atlas.begin_frame(5);
    prims.clear();
    payloads.clear();
    IconEmitContext::new(&mut atlas, 1.0)
        .with_high_contrast(false)
        .emit_icon(
            &source,
            rect,
            IconRenderOptions::new(Token::ACCENT),
            &mut prims,
            &mut payloads,
        );
    assert_eq!(prims.len(), 1);
    assert_eq!(prims[0].prim_type(), PrimType::Image);
    assert_eq!(prims[0].fill_token_or_uv, Token::NONE.index() as u32);
    assert!((prims[0].opacity() - 1.0).abs() < 0.02);
    assert_eq!(atlas.stats().rasterizations, rasterizations_before_restore);
    assert_eq!(atlas.stats().cache_hits, hits_before_restore + 1);
}

#[test]
fn layered_embedded_multicolor_svg_high_contrast_disabled_and_restore() {
    let rect = Rect::new(0.0, 0.0, 24.0, 24.0);
    let layered = IconSource::Layered(LayeredIconSource::new(vec![
        IconLayer::new(
            IconLayerSource::Fluent {
                icon: FluentIcon::Folder,
                variant: IconVariant::Regular,
            },
            IconLayerColor::Foreground,
        ),
        IconLayer::new(
            IconLayerSource::Svg(SvgIconSource::multicolor_static(MULTICOLOR_SVG)),
            IconLayerColor::Foreground,
        ),
    ]));

    let mut atlas = IconAtlas::new();
    let emit_case = |atlas: &mut IconAtlas, frame: u64, high_contrast: bool, disabled: bool| {
        atlas.begin_frame(frame);
        let mut prims = Vec::new();
        let mut payloads = Vec::new();
        IconEmitContext::new(atlas, 1.0)
            .with_high_contrast(high_contrast)
            .emit_icon(
                &layered,
                rect,
                IconRenderOptions::new(Token::ICON_PRIMARY).with_disabled(disabled),
                &mut prims,
                &mut payloads,
            );
        prims
    };

    // 常规 + 启用：层 0 为单色 Glyph，层 1 为原彩 Image。
    let normal_enabled = emit_case(&mut atlas, 1, false, false);
    assert_eq!(normal_enabled.len(), 2);
    assert_eq!(normal_enabled[0].prim_type(), PrimType::Glyph);
    assert_eq!(
        normal_enabled[0].fill_token_or_uv,
        Token::ICON_PRIMARY.index() as u32
    );
    assert_eq!(normal_enabled[1].prim_type(), PrimType::Image);
    assert!((normal_enabled[1].opacity() - 1.0).abs() < 0.02);

    // 常规 + 禁用：层 0 走 TEXT_DISABLED，层 1 原彩应用 WINUI_DISABLED_OPACITY。
    let normal_disabled = emit_case(&mut atlas, 2, false, true);
    assert_eq!(normal_disabled.len(), 2);
    assert_eq!(normal_disabled[0].prim_type(), PrimType::Glyph);
    assert_eq!(
        normal_disabled[0].fill_token_or_uv,
        Token::TEXT_DISABLED.index() as u32
    );
    assert_eq!(normal_disabled[1].prim_type(), PrimType::Image);
    assert!((normal_disabled[1].opacity() - WINUI_DISABLED_OPACITY).abs() < 0.02);

    // 高对比度 + 启用：层 1 多色 SVG 降级为 R8 Glyph + TEXT_PRIMARY，不透明度 1.0。
    let hc_enabled = emit_case(&mut atlas, 3, true, false);
    assert_eq!(hc_enabled.len(), 2);
    assert_eq!(hc_enabled[0].prim_type(), PrimType::Glyph);
    assert_eq!(hc_enabled[1].prim_type(), PrimType::Glyph);
    assert_eq!(
        hc_enabled[1].fill_token_or_uv,
        Token::TEXT_PRIMARY.index() as u32
    );
    assert!((hc_enabled[1].opacity() - 1.0).abs() < 0.02);

    // 高对比度 + 禁用：两层均为 R8 Glyph + TEXT_DISABLED，且无双重透明度衰减。
    let hc_disabled = emit_case(&mut atlas, 4, true, true);
    assert_eq!(hc_disabled.len(), 2);
    for (idx, prim) in hc_disabled.iter().enumerate() {
        assert_eq!(prim.prim_type(), PrimType::Glyph);
        assert_eq!(prim.fill_token_or_uv, Token::TEXT_DISABLED.index() as u32);
        assert!(
            (prim.opacity() - 1.0).abs() < 0.02,
            "layer {idx} in high-contrast disabled state must not double-attenuate opacity"
        );
    }

    // 切回常规主题 + 启用：原彩恢复且命中已有缓存零重光栅化。
    let rasters_before = atlas.stats().rasterizations;
    let restored = emit_case(&mut atlas, 5, false, false);
    assert_eq!(restored.len(), 2);
    assert_eq!(restored[0].prim_type(), PrimType::Glyph);
    assert_eq!(restored[1].prim_type(), PrimType::Image);
    assert_eq!(restored[1].fill_token_or_uv, Token::NONE.index() as u32);
    assert!((restored[1].opacity() - 1.0).abs() < 0.02);
    assert_eq!(atlas.stats().rasterizations, rasters_before);
}

#[test]
fn direct_color_protects_fluent_color_duotone_presets_and_three_slot_semantic_svg() {
    let rect = Rect::new(0.0, 0.0, 24.0, 24.0);
    let direct = Color::rgb(0.9, 0.15, 0.2);
    let direct_flag = direct_rgba_flag_mask();

    let mut atlas = IconAtlas::new();
    atlas.begin_frame(1);

    // 1. FluentColorIcon：绝不染色 PRIM_IMAGE。
    let mut cmds = vec![
        IconDrawCommand::centered(
            IconSource::fluent_color(FluentColorIcon::Folder),
            rect,
            20.0,
            IconRenderOptions::default(),
        )
        .with_direct_color(direct),
    ];
    let mut prims = Vec::new();
    let mut payloads = Vec::new();
    IconEmitContext::new(&mut atlas, 1.0).resolve_commands(
        &mut cmds,
        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        &mut prims,
        &mut payloads,
    );
    assert_eq!(prims.len(), 1);
    assert_eq!(prims[0].prim_type(), PrimType::Image);
    assert_eq!(prims[0].prim_type_and_flags & direct_flag, 0);
    assert_eq!(prims[0].fill_token_or_uv, Token::NONE.index() as u32);

    // 2. DuotonePreset（含 Accent / AccentSoft / Secondary 层）：非前景强调/次级/柔和层绝不被 direct_color 污染。
    for (preset, expected_layer1_token) in [
        (DuotonePreset::Copy, Token::ICON_ACCENT),
        (DuotonePreset::FolderAccent, Token::ICON_ACCENT_SOFT),
        (DuotonePreset::HiddenItems, Token::ICON_ACCENT),
        (DuotonePreset::Star, Token::ICON_ACCENT),
    ] {
        let mut d_cmds = vec![
            IconDrawCommand::centered(
                IconSource::duotone(preset),
                rect,
                20.0,
                IconRenderOptions::default(),
            )
            .with_direct_color(direct),
        ];
        prims.clear();
        payloads.clear();
        IconEmitContext::new(&mut atlas, 1.0).resolve_commands(
            &mut d_cmds,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            &mut prims,
            &mut payloads,
        );
        assert_eq!(
            prims.len(),
            2,
            "duotone preset {preset:?} must emit 2 glyph layers"
        );
        assert_eq!(prims[0].prim_type(), PrimType::Glyph);
        assert_eq!(prims[1].prim_type(), PrimType::Glyph);
        // 第 2 层（Accent / AccentSoft）绝不被 direct_color 污染。
        assert_eq!(
            prims[1].prim_type_and_flags & direct_flag,
            0,
            "duotone preset {preset:?} accent/soft layer must never receive DIRECT_RGBA_FILL"
        );
        assert_eq!(
            prims[1].fill_token_or_uv,
            expected_layer1_token.index() as u32
        );
        // HiddenItems 与 Star 的第 0 层为 IconLayerColor::Secondary，同样绝不被污染。
        if matches!(preset, DuotonePreset::HiddenItems | DuotonePreset::Star) {
            assert_eq!(prims[0].prim_type_and_flags & direct_flag, 0);
            assert_eq!(
                prims[0].fill_token_or_uv,
                Token::ICON_SECONDARY.index() as u32
            );
        }
    }

    // 3. 3 语义槽 SemanticTokens SVG：direct_color 仅作用于第 0 槽 primary，第 1/2 槽保持语义令牌不被污染。
    let semantic_src = IconSource::Svg(SvgIconSource::semantic_static(
        TRI_SLOT_SEMANTIC_SVG,
        Token::ICON_PRIMARY,
        Token::ICON_ACCENT,
    ));
    let mut s_cmds = vec![
        IconDrawCommand::centered(semantic_src, rect, 20.0, IconRenderOptions::default())
            .with_direct_color(direct),
    ];
    prims.clear();
    payloads.clear();
    IconEmitContext::new(&mut atlas, 1.0).resolve_commands(
        &mut s_cmds,
        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        &mut prims,
        &mut payloads,
    );
    assert_eq!(prims.len(), 3);
    assert_eq!(prims[0].prim_type(), PrimType::Glyph);
    assert_ne!(
        prims[0].prim_type_and_flags & direct_flag,
        0,
        "slot 0 (primary) of SemanticTokens SVG must accept direct_color"
    );
    assert_eq!(prims[1].prim_type(), PrimType::Glyph);
    assert_eq!(
        prims[1].prim_type_and_flags & direct_flag,
        0,
        "slot 1 (accent) of SemanticTokens SVG must not be polluted by direct_color"
    );
    assert_eq!(prims[1].fill_token_or_uv, Token::ICON_ACCENT.index() as u32);
    assert_eq!(prims[2].prim_type(), PrimType::Glyph);
    assert_eq!(
        prims[2].prim_type_and_flags & direct_flag,
        0,
        "slot 2 (secondary) of SemanticTokens SVG must not be polluted by direct_color"
    );
    assert_eq!(
        prims[2].fill_token_or_uv,
        Token::ICON_SECONDARY.index() as u32
    );

    // 4. 非法/空 SVG 在 3 种 SvgColorMode 下通过 IconEmitContext 发射均不 panic、发射 0 图元且不污染图集。
    let mut clean_atlas = IconAtlas::new();
    clean_atlas.begin_frame(1);
    let broken_sources = [
        IconSource::Svg(SvgIconSource::monochrome_static("")),
        IconSource::Svg(SvgIconSource::multicolor_static("<<<broken>>>")),
        IconSource::Svg(SvgIconSource::semantic_static(
            "<svg><g fill='currentColor'><rect",
            Token::ICON_PRIMARY,
            Token::ICON_ACCENT,
        )),
    ];
    prims.clear();
    payloads.clear();
    {
        let mut ctx = IconEmitContext::new(&mut clean_atlas, 1.0);
        for src in &broken_sources {
            ctx.emit_icon(
                src,
                rect,
                IconRenderOptions::default(),
                &mut prims,
                &mut payloads,
            );
        }
    }
    assert!(prims.is_empty());
    assert!(payloads.is_empty());
    assert_eq!(clean_atlas.stats().r8_entries, 0);
    assert_eq!(clean_atlas.stats().rgba8_entries, 0);
}

#[test]
fn icon_filter_mode_auto_and_explicit_overrides_across_sources() {
    let rect = Rect::new(0.0, 0.0, 24.0, 24.0);
    let multicolor_svg = IconSource::Svg(SvgIconSource::multicolor_static(MULTICOLOR_SVG));
    let layered_multicolor = IconSource::Layered(LayeredIconSource::new(vec![IconLayer::new(
        IconLayerSource::Svg(SvgIconSource::multicolor_static(MULTICOLOR_SVG)),
        IconLayerColor::Foreground,
    )]));

    let sources = [
        (
            "FluentColor",
            IconSource::fluent_color(FluentColorIcon::Home),
        ),
        ("MulticolorSvg", multicolor_svg),
        ("LayeredMulticolorSvg", layered_multicolor),
    ];

    let mut atlas = IconAtlas::new();
    atlas.begin_frame(1);

    for (label, source) in &sources {
        let mut cmds = vec![
            // Auto + transform_idx == 0 -> Nearest
            IconDrawCommand::centered(
                source.clone(),
                rect,
                20.0,
                IconRenderOptions::default().with_filter(IconFilterMode::Auto),
            ),
            // Auto + transform_idx != 0 -> Bilinear
            IconDrawCommand::centered(
                source.clone(),
                rect,
                20.0,
                IconRenderOptions::default().with_filter(IconFilterMode::Auto),
            )
            .with_transform(2),
            // Explicit Nearest + transform_idx != 0 -> Nearest
            IconDrawCommand::centered(
                source.clone(),
                rect,
                20.0,
                IconRenderOptions::default().with_filter(IconFilterMode::Nearest),
            )
            .with_transform(5),
            // Explicit Bilinear + transform_idx == 0 -> Bilinear
            IconDrawCommand::centered(
                source.clone(),
                rect,
                20.0,
                IconRenderOptions::default().with_filter(IconFilterMode::Bilinear),
            ),
        ];

        let mut prims = Vec::new();
        let mut payloads = Vec::new();
        IconEmitContext::new(&mut atlas, 1.0).resolve_commands(
            &mut cmds,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            &mut prims,
            &mut payloads,
        );

        assert_eq!(prims.len(), 4, "{label}: expected 4 primitives");
        assert_eq!(payloads.len(), 4, "{label}: expected 4 payloads");
        for prim in &prims {
            assert_eq!(
                prim.prim_type(),
                PrimType::Image,
                "{label}: must emit Image"
            );
        }
        assert_eq!(
            payloads[0].image_filter(),
            ExternalTextureFilter::Nearest,
            "{label}: Auto + tx==0 must select Nearest"
        );
        assert_eq!(
            payloads[1].image_filter(),
            ExternalTextureFilter::Bilinear,
            "{label}: Auto + tx!=0 must select Bilinear"
        );
        assert_eq!(
            payloads[2].image_filter(),
            ExternalTextureFilter::Nearest,
            "{label}: explicit Nearest must override tx!=0"
        );
        assert_eq!(
            payloads[3].image_filter(),
            ExternalTextureFilter::Bilinear,
            "{label}: explicit Bilinear must override tx==0"
        );
    }

    // 高对比度下即使带非零 transform_idx 与显式 Bilinear，仍降级为 R8 PrimType::Glyph。
    let mut hc_cmds = vec![
        IconDrawCommand::centered(
            IconSource::fluent_color(FluentColorIcon::Home),
            rect,
            20.0,
            IconRenderOptions::default().with_filter(IconFilterMode::Bilinear),
        )
        .with_transform(3),
    ];
    let mut hc_prims = Vec::new();
    let mut hc_payloads = Vec::new();
    IconEmitContext::new(&mut atlas, 1.0)
        .with_high_contrast(true)
        .resolve_commands(
            &mut hc_cmds,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            &mut hc_prims,
            &mut hc_payloads,
        );
    assert_eq!(hc_prims.len(), 1);
    assert_eq!(hc_prims[0].prim_type(), PrimType::Glyph);
}

#[test]
fn navigation_view_and_vertical_tab_strip_high_contrast_and_disabled_contract() {
    let mut atlas = IconAtlas::new();
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();

    // 1. NavigationView：2 枚 FluentColorIcon（其中 1 枚禁用）+ 1 枚 DuotonePreset。
    let nav_desc = NavigationViewDesc::new(
        Rect::new(0.0, 0.0, 960.0, 600.0),
        vec![
            NavigationViewMenuItem::item(
                NavigationViewItem::new(1, "Home").with_icon(FluentColorIcon::Home),
            ),
            NavigationViewMenuItem::item(
                NavigationViewItem::new(2, "Files").with_icon(DuotonePreset::NavigationPane),
            ),
            NavigationViewMenuItem::item(
                NavigationViewItem::new(3, "Disabled")
                    .with_icon(FluentColorIcon::Settings)
                    .enabled(false),
            ),
        ],
    )
    .pane_display_mode(NavigationViewPaneDisplayMode::Left)
    .is_pane_open(true)
    .is_settings_visible(false)
    .selected_item(Some(1));
    let mut nav_state = NavigationViewState::from_desc(&nav_desc);
    nav_state.set_animations_enabled(false, &nav_desc);

    let mut nav_counts = Vec::new();
    for (step, (disabled, high_contrast)) in [
        (false, false),
        (true, false),
        (false, true),
        (true, true),
        (false, false),
    ]
    .into_iter()
    .enumerate()
    {
        atlas.begin_frame((step + 1) as u64);
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: (step + 1) as u64,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let mut emitted = emit_navigation_view(
            100,
            &nav_desc,
            control_state(disabled),
            &nav_state,
            &mut text_ctx,
        );
        IconEmitContext::new(&mut atlas, 1.0)
            .with_high_contrast(high_contrast)
            .resolve_widget_output(
                &mut emitted.output,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );

        nav_counts.push(emitted.output.primitives.len());
        let image_count = emitted
            .output
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .count();
        if high_contrast {
            assert_eq!(
                image_count, 0,
                "NavigationView in HighContrast must downgrade all FluentColorIcon to Glyph"
            );
        } else {
            assert_eq!(
                image_count, 2,
                "NavigationView in normal mode must emit 2 FluentColorIcon Image primitives"
            );
        }
    }
    assert!(
        nav_counts.windows(2).all(|w| w[0] == w[1]),
        "NavigationView primitive count must stay constant across enabled/disabled/high-contrast: {nav_counts:?}"
    );

    // 2. VerticalTabStrip：2 枚 FluentColorIcon + 1 枚 DuotonePreset。
    let mut pinned = WorkspaceTabVisualItem::new(1, "Pinned").with_icon(FluentColorIcon::Folder);
    pinned.pinned = true;
    let regular_color =
        WorkspaceTabVisualItem::new(2, "Settings").with_icon(FluentColorIcon::Settings);
    let regular_duotone =
        WorkspaceTabVisualItem::new(3, "Nav").with_icon(DuotonePreset::NavigationPane);
    let strip = VerticalTabStripWidget::new(300, vec![pinned, regular_color, regular_duotone]);
    let strip_rect = Rect::new(0.0, 0.0, 240.0, 420.0);

    let mut strip_counts = Vec::new();
    for (step, (disabled, high_contrast)) in [
        (false, false),
        (true, false),
        (false, true),
        (true, true),
        (false, false),
    ]
    .into_iter()
    .enumerate()
    {
        atlas.begin_frame((step + 10) as u64);
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: (step + 10) as u64,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let state = ();
        let mut out = strip.emit_laid_out(
            300,
            strip_rect,
            control_state(disabled),
            &state,
            &mut text_ctx,
        );
        // 垂直标签组头折叠箭头已升级为矢量 Chevron 图标（#2593），图标总数由 5 增至 6。
        assert_eq!(out.icons.len(), 6);
        IconEmitContext::new(&mut atlas, 1.0)
            .with_high_contrast(high_contrast)
            .resolve_widget_output(
                &mut out,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );

        strip_counts.push(out.primitives.len());
        let image_count = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .count();
        if high_contrast {
            assert_eq!(
                image_count, 0,
                "VerticalTabStrip in HighContrast must downgrade FluentColorIcon to Glyph"
            );
        } else {
            assert_eq!(
                image_count, 2,
                "VerticalTabStrip in normal mode must emit 2 FluentColorIcon Image primitives"
            );
        }
    }
    assert!(
        strip_counts.windows(2).all(|w| w[0] == w[1]),
        "VerticalTabStrip primitive count must stay constant across enabled/disabled/high-contrast: {strip_counts:?}"
    );
}

#[test]
fn command_and_button_widgets_high_contrast_and_disabled_contract() {
    let mut atlas = IconAtlas::new();
    let rect = Rect::new(0.0, 0.0, 140.0, 32.0);
    let scenarios = [
        (false, false),
        (true, false),
        (false, true),
        (true, true),
        (false, false),
    ];

    let check_color_icon_widget =
        |name: &str,
         atlas: &mut IconAtlas,
         mut emit_fn: Box<dyn FnMut(ControlState) -> unbound_widgets::WidgetOutput>| {
            let mut counts = Vec::with_capacity(scenarios.len());
            for (idx, (disabled, high_contrast)) in scenarios.into_iter().enumerate() {
                atlas.begin_frame((idx + 1) as u64);
                let mut out = emit_fn(control_state(disabled));
                assert_eq!(out.icons.len(), 1, "{name}: expected 1 icon command");
                assert_eq!(
                    out.icons[0].options.disabled, disabled,
                    "{name}: icon command must propagate disabled={disabled}"
                );
                let pre_len = out.primitives.len();
                IconEmitContext::new(atlas, 1.0)
                    .with_high_contrast(high_contrast)
                    .resolve_widget_output(
                        &mut out,
                        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
                    );
                assert_eq!(
                    out.primitives.len(),
                    pre_len + 1,
                    "{name}: FluentColorIcon must resolve to exactly 1 primitive"
                );
                counts.push(out.primitives.len());

                let icon_prim = &out.primitives[pre_len];
                if high_contrast {
                    assert_eq!(
                        icon_prim.prim_type(),
                        PrimType::Glyph,
                        "{name}: HighContrast must downgrade FluentColorIcon to Glyph"
                    );
                    let expected_token = if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::TEXT_PRIMARY
                    };
                    assert_eq!(
                        icon_prim.fill_token_or_uv,
                        expected_token.index() as u32,
                        "{name}: HighContrast token mismatch for disabled={disabled}"
                    );
                    assert!((icon_prim.opacity() - 1.0).abs() < 0.02);
                } else {
                    assert_eq!(
                        icon_prim.prim_type(),
                        PrimType::Image,
                        "{name}: normal mode must emit Image for FluentColorIcon"
                    );
                    let expected_opacity = if disabled {
                        WINUI_DISABLED_OPACITY
                    } else {
                        1.0
                    };
                    assert!(
                        (icon_prim.opacity() - expected_opacity).abs() < 0.02,
                        "{name}: normal mode opacity mismatch for disabled={disabled}, got {}",
                        icon_prim.opacity()
                    );
                }
            }
            assert!(
                counts.windows(2).all(|w| w[0] == w[1]),
                "{name}: primitive count diverged across states: {counts:?}"
            );
        };

    // 1. ToolbarItem
    let tb_desc = ToolbarDesc::new(
        Rect::new(0.0, 0.0, 220.0, 32.0),
        vec![ToolbarItem::button(1, "Folder").with_icon(FluentColorIcon::Folder)],
    );
    let tb_layout = tb_desc.layout();
    let tb_rect = tb_layout.rects[0].expect("toolbar button rect");
    let tb_state = ToolbarState::new();
    let tb_tokens = ToolbarTokens::standard();
    check_color_icon_widget(
        "ToolbarItem",
        &mut atlas,
        Box::new(move |ctrl| {
            emit_toolbar_item(&tb_desc, &tb_state, 0, tb_rect, ctrl, &[], tb_tokens)
        }),
    );

    // 2. AppBarButtonDesc
    let app_bar_btn = AppBarButtonDesc::new(rect, "Files").with_icon(FluentColorIcon::FolderOpen);
    check_color_icon_widget(
        "AppBarButtonDesc",
        &mut atlas,
        Box::new(move |ctrl| emit_app_bar_button(1, &app_bar_btn, ctrl, &mut [])),
    );

    // 3. AppBarToggleButtonDesc
    let app_bar_toggle =
        AppBarToggleButtonDesc::new(rect, "Pin", true).with_icon(FluentColorIcon::Favorites);
    check_color_icon_widget(
        "AppBarToggleButtonDesc",
        &mut atlas,
        Box::new(move |ctrl| emit_app_bar_toggle_button(2, &app_bar_toggle, ctrl, &mut [])),
    );

    // 4. SplitButtonDesc
    let split_desc = SplitButtonDesc::new(rect, "New").with_icon(FluentColorIcon::Workspace);
    let split_state = SplitButtonState::new();
    check_color_icon_widget(
        "SplitButtonDesc",
        &mut atlas,
        Box::new(move |ctrl| emit_split_button(3, &split_desc, &split_state, ctrl)),
    );

    // 5. ToggleButtonDesc
    let toggle_desc =
        ToggleButtonDesc::new(rect, "Settings", true).with_icon(FluentColorIcon::Settings);
    let toggle_state = ToggleButtonState::new(true);
    check_color_icon_widget(
        "ToggleButtonDesc",
        &mut atlas,
        Box::new(move |ctrl| emit_toggle_button(4, &toggle_desc, &toggle_state, ctrl)),
    );

    // 6. DropDownButtonDesc
    let drop_down_desc = DropDownButtonDesc::new(rect, "Drive").with_icon(FluentColorIcon::Drive);
    let drop_down_state = DropDownButtonState::new();
    check_color_icon_widget(
        "DropDownButtonDesc",
        &mut atlas,
        Box::new(move |ctrl| {
            emit_drop_down_button(5, &drop_down_desc, &drop_down_state, ctrl, &mut [])
        }),
    );

    // 7. Breadcrumb::Crumb
    let crumb_desc = BreadcrumbDesc::new(
        Rect::new(0.0, 0.0, 400.0, 24.0),
        vec![
            Crumb::new(1, "Home").with_icon(FluentColorIcon::Home),
            Crumb::new(2, "Docs").with_icon(FluentColorIcon::FolderDocuments),
        ],
    );
    let crumb_slots = crumb_desc.layout(&[80.0, 100.0]);
    let first_slot = crumb_slots[0];
    let crumb_tokens = BreadcrumbTokens::standard();
    check_color_icon_widget(
        "Breadcrumb::Crumb",
        &mut atlas,
        Box::new(move |ctrl| emit_crumb(&crumb_desc, &first_slot, ctrl, &[], crumb_tokens)),
    );
}

#[test]
fn alert_and_toast_override_vs_default_severity_high_contrast_and_disabled_contract() {
    let mut atlas = IconAtlas::new();
    let scenarios = [
        (false, false),
        (true, false),
        (false, true),
        (true, true),
        (false, false),
    ];

    // 1. AlertDesc：默认 Severity vs 覆写 FluentColorIcon。
    let alert_rect = Rect::new(0.0, 0.0, 420.0, 56.0);
    let default_alert = AlertDesc::new(alert_rect, Severity::Warning, "Disk almost full");
    let override_alert = AlertDesc::new(alert_rect, Severity::Warning, "Disk almost full")
        .with_icon(FluentColorIcon::Storage);

    let mut default_alert_counts = Vec::new();
    let mut override_alert_counts = Vec::new();
    for (idx, (disabled, high_contrast)) in scenarios.into_iter().enumerate() {
        atlas.begin_frame((idx + 1) as u64);

        let mut def_out = emit_alert(10, &default_alert, &[], control_state(disabled));
        assert_eq!(
            def_out.icons.len(),
            1,
            "default copyable AlertDesc must emit only the compact copy FluentIcon::Copy command"
        );
        assert_eq!(
            def_out.icons[0].source,
            IconSource::fluent(FluentIcon::Copy)
        );
        IconEmitContext::new(&mut atlas, 1.0)
            .with_high_contrast(high_contrast)
            .resolve_widget_output(
                &mut def_out,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );
        default_alert_counts.push(def_out.primitives.len());
        assert_eq!(def_out.primitives.len(), 6);

        let mut ov_out = emit_alert(11, &override_alert, &[], control_state(disabled));
        assert_eq!(ov_out.icons.len(), 2);
        assert_eq!(ov_out.icons[0].options.disabled, disabled);
        assert_eq!(ov_out.icons[1].source, IconSource::fluent(FluentIcon::Copy));
        assert_eq!(ov_out.icons[1].options.disabled, disabled);
        let pre_len = ov_out.primitives.len();
        assert_eq!(pre_len, 2);
        IconEmitContext::new(&mut atlas, 1.0)
            .with_high_contrast(high_contrast)
            .resolve_widget_output(
                &mut ov_out,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );
        override_alert_counts.push(ov_out.primitives.len());
        assert_eq!(ov_out.primitives.len(), 4);
        assert_eq!(ov_out.primitives[pre_len + 1].prim_type(), PrimType::Glyph);

        let icon_prim = &ov_out.primitives[pre_len];
        if high_contrast {
            assert_eq!(icon_prim.prim_type(), PrimType::Glyph);
            let expected = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            assert_eq!(icon_prim.fill_token_or_uv, expected.index() as u32);
        } else {
            assert_eq!(icon_prim.prim_type(), PrimType::Image);
            let expected_opacity = if disabled {
                WINUI_DISABLED_OPACITY
            } else {
                1.0
            };
            assert!((icon_prim.opacity() - expected_opacity).abs() < 0.02);
        }
    }
    assert!(default_alert_counts.windows(2).all(|w| w[0] == w[1]));
    assert!(override_alert_counts.windows(2).all(|w| w[0] == w[1]));

    // 2. ToastEntry：默认语义图标 vs 覆写 FluentColorIcon（顶层 OverlaySurface::toast 通道）。
    let toast_rect = Rect::new(900.0, 600.0, 320.0, 68.0);
    let mut default_toast = ToastEntry::new(20, "Sync finished", Severity::Success).copyable(true);
    default_toast.y_spring.value = 0.0;
    default_toast.opacity_spring.value = 1.0;

    let mut override_toast = ToastEntry::new(21, "Sync finished", Severity::Success)
        .copyable(true)
        .with_icon(FluentColorIcon::TaskCenter);
    override_toast.y_spring.value = 0.0;
    override_toast.opacity_spring.value = 1.0;

    let mut default_toast_counts = Vec::new();
    let mut override_toast_counts = Vec::new();
    for (idx, (disabled, high_contrast)) in scenarios.into_iter().enumerate() {
        atlas.begin_frame((idx + 20) as u64);

        let mut def_res = emit_toast(20, &default_toast, toast_rect, &[], control_state(disabled));
        let def_ov = &def_res.output.overlays[0];
        assert_eq!(
            def_ov.icons.len(),
            3,
            "copyable ToastEntry must emit leading semantic icon + close icon + copy icon"
        );
        assert_eq!(
            def_ov.icons[0].source,
            IconSource::fluent(FluentIcon::Check)
        );
        assert_eq!(
            def_ov.icons[1].source,
            IconSource::fluent(FluentIcon::Close)
        );
        assert_eq!(def_ov.icons[2].source, IconSource::fluent(FluentIcon::Copy));
        IconEmitContext::new(&mut atlas, 1.0)
            .with_high_contrast(high_contrast)
            .resolve_widget_output(
                &mut def_res.output,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );
        default_toast_counts.push(def_res.output.overlays[0].primitives.len());
        assert_eq!(def_res.output.overlays[0].primitives.len(), 5);

        let mut ov_res = emit_toast(
            21,
            &override_toast,
            toast_rect,
            &[],
            control_state(disabled),
        );
        let ov_surface = &ov_res.output.overlays[0];
        assert_eq!(ov_surface.icons.len(), 3);
        assert_eq!(ov_surface.icons[0].options.disabled, disabled);
        assert_eq!(
            ov_surface.icons[1].source,
            IconSource::fluent(FluentIcon::Close)
        );
        assert_eq!(
            ov_surface.icons[2].source,
            IconSource::fluent(FluentIcon::Copy)
        );
        assert_eq!(ov_surface.icons[2].options.disabled, disabled);
        let pre_len = ov_surface.primitives.len();
        assert_eq!(pre_len, 2);
        IconEmitContext::new(&mut atlas, 1.0)
            .with_high_contrast(high_contrast)
            .resolve_widget_output(
                &mut ov_res.output,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );
        override_toast_counts.push(ov_res.output.overlays[0].primitives.len());
        assert_eq!(ov_res.output.overlays[0].primitives.len(), 5);
        assert_eq!(
            ov_res.output.overlays[0].primitives[pre_len + 2].prim_type(),
            PrimType::Glyph
        );

        let icon_prim = &ov_res.output.overlays[0].primitives[pre_len];
        if high_contrast {
            assert_eq!(icon_prim.prim_type(), PrimType::Glyph);
            let expected = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            assert_eq!(icon_prim.fill_token_or_uv, expected.index() as u32);
        } else {
            assert_eq!(icon_prim.prim_type(), PrimType::Image);
            // Toast 禁用态下图标仅由渲染管线执行单次 WINUI_DISABLED_OPACITY 衰减，不与卡片 0.6 叠加。
            let expected_opacity = if disabled {
                WINUI_DISABLED_OPACITY
            } else {
                1.0
            };
            assert!((icon_prim.opacity() - expected_opacity).abs() < 0.02);
        }
    }
    assert!(default_toast_counts.windows(2).all(|w| w[0] == w[1]));
    assert!(override_toast_counts.windows(2).all(|w| w[0] == w[1]));
    assert_eq!(
        WidgetIcon::from(FluentColorIcon::TaskCenter),
        WidgetIcon::fluent_color(FluentColorIcon::TaskCenter)
    );
}

#[test]
fn notice_family_compact_copy_button_uses_monochrome_fluent_icon_channel() {
    use unbound_widgets::banner::{BannerDesc, emit_banner};
    use unbound_widgets::notice::{NoticeEntry, NoticeGlyphSet, NoticeRenderOptions, emit_notice};

    let rect = Rect::new(0.0, 0.0, 420.0, 64.0);
    let mut atlas = IconAtlas::new();
    let scenarios = [(false, false), (true, false), (false, true), (true, true)];

    for (name, emit_fn) in [
        (
            "Alert",
            Box::new(move |copied: bool, ctrl: ControlState| {
                let mut desc = AlertDesc::new(rect, Severity::Info, "Notice");
                desc.copied = copied;
                emit_alert(1, &desc, &[], ctrl)
            }) as Box<dyn Fn(bool, ControlState) -> unbound_widgets::WidgetOutput>,
        ),
        (
            "Banner",
            Box::new(move |copied: bool, ctrl: ControlState| {
                let mut desc = BannerDesc::new(rect, "Notice", Severity::Info);
                desc.copied = copied;
                emit_banner(2, &desc, ctrl, &[])
            }),
        ),
        (
            "NoticeStandardCard",
            Box::new(move |copied: bool, ctrl: ControlState| {
                let entry = NoticeEntry::standard_card(3, "Notice", "Detail")
                    .with_severity(Severity::Info)
                    .with_copyable(true);
                emit_notice(
                    3,
                    &entry,
                    rect,
                    &NoticeGlyphSet::default(),
                    ctrl,
                    NoticeRenderOptions {
                        copied,
                        ..NoticeRenderOptions::default()
                    },
                )
                .output
            }),
        ),
        (
            "NoticeSystemBanner",
            Box::new(move |copied: bool, ctrl: ControlState| {
                let entry = NoticeEntry::system_banner(4, "Notice", "Detail")
                    .with_severity(Severity::Info)
                    .with_copyable(true);
                emit_notice(
                    4,
                    &entry,
                    rect,
                    &NoticeGlyphSet::default(),
                    ctrl,
                    NoticeRenderOptions {
                        copied,
                        ..NoticeRenderOptions::default()
                    },
                )
                .output
            }),
        ),
        (
            "Toast",
            Box::new(move |copied: bool, ctrl: ControlState| {
                let mut entry = ToastEntry::new(5, "Notice", Severity::Info).copyable(true);
                entry.copied = copied;
                entry.y_spring.value = 0.0;
                entry.opacity_spring.value = 1.0;
                emit_toast(5, &entry, rect, &[], ctrl).output
            }),
        ),
    ] {
        let mut raw_counts = Vec::new();
        let mut resolved_counts = Vec::new();
        for copied in [false, true] {
            let expected_icon = if copied {
                FluentIcon::Check
            } else {
                FluentIcon::Copy
            };
            for (idx, (disabled, high_contrast)) in scenarios.into_iter().enumerate() {
                atlas.begin_frame((idx + 100) as u64);
                let mut out = emit_fn(copied, control_state(disabled));
                let is_overlay = !out.overlays.is_empty();
                let (pre_len, icon_count) = if is_overlay {
                    let ov = &out.overlays[0];
                    assert!(
                        ov.icons
                            .iter()
                            .any(|ic| ic.source == IconSource::fluent(expected_icon)),
                        "{name} (copied={copied}) overlay must emit {expected_icon:?}"
                    );
                    (ov.primitives.len(), ov.icons.len())
                } else {
                    assert_eq!(
                        out.icons.len(),
                        1,
                        "{name} (copied={copied}) must emit exactly 1 copy icon command"
                    );
                    assert_eq!(
                        out.icons[0].source,
                        IconSource::fluent(expected_icon),
                        "{name} (copied={copied}) must emit {expected_icon:?}"
                    );
                    (out.primitives.len(), out.icons.len())
                };
                raw_counts.push(pre_len);
                IconEmitContext::new(&mut atlas, 1.0)
                    .with_high_contrast(high_contrast)
                    .resolve_widget_output(
                        &mut out,
                        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
                    );
                let prims = if is_overlay {
                    &out.overlays[0].primitives
                } else {
                    &out.primitives
                };
                assert_eq!(
                    prims.len(),
                    pre_len + icon_count,
                    "{name} (copied={copied}) icons must resolve to 1 glyph primitive each"
                );
                assert_eq!(
                    prims[pre_len + icon_count - 1].prim_type(),
                    PrimType::Glyph,
                    "{name} copy icon must stay monochrome (ADR-0078)"
                );
                resolved_counts.push(prims.len());
            }
        }
        assert!(
            raw_counts.windows(2).all(|w| w[0] == w[1]),
            "{name} raw primitive counts diverged across copied/disabled states: {raw_counts:?}"
        );
        assert!(
            resolved_counts.windows(2).all(|w| w[0] == w[1]),
            "{name} resolved primitive counts diverged across copied/disabled/HC states: {resolved_counts:?}"
        );
    }
}
