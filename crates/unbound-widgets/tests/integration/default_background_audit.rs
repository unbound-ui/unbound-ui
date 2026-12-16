//! 全控件默认态背景审计与单一底板所有权门禁（ADR-0132 / #1872）。
//!
//! 守卫以下外部可观测契约：
//! 1. 12 处 A 级控件在 Dark 与 Light 双主题默认态下不再发射与父级 `Token::SURFACE` 同色的全幅不透明背景，
//!    同时保留背景图元槽位以守住 24 态恒定图元数（`stable_shape`）。
//! 2. `GenericDataTable` 外框与偶数行均透明透出父级底板（保留 1px 外描边与奇数行 `SURFACE_SUNKEN` 斑马纹），
//!    消除单控件自嵌套同色叠压。
//! 3. `TitleBarChrome` 在透明 `HEADER_BG` 主题（Dark / Light）下不再回退发射 `Token::SURFACE`，
//!    在非透明 `HEADER_BG` 主题（HighContrast）下正常绘制实色底板。
//! 4. `DockPane` 默认面板底色在 Dark / Light 双主题下与 `Token::SURFACE` 保持清晰明度阶梯。
//! 5. `ScrollViewer` 与 `ScrollPresenter` 默认透明无边框，且显式开启 `show_card_chrome` 后恢复卡片底板与边框。

use unbound_gpu::data::{GpuPrimitiveInstance, PrimType};
use unbound_math::{Color, Rect};
use unbound_text::{GlyphCache, TextEngine};
use unbound_theme::win11;
use unbound_theme::{ThemeKind, ThemeLut, ThemeSet, Token};
use unbound_widgets::catalog::probe_widget;
use unbound_widgets::dock::{DockTab, DockTokens, DockTree, emit_dock_pane};
use unbound_widgets::generic_data_table::{
    DataColumnSpec, GenericDataTableDesc, GenericDataTableState, emit_generic_data_table,
};
use unbound_widgets::property_grid::PropertyGridTokens;
use unbound_widgets::scroll_presenter::{ScrollPresenterDesc, emit_scroll_presenter};
use unbound_widgets::scroll_viewer::{ScrollViewerDesc, emit_scroll_viewer};
use unbound_widgets::tabs::{
    TAB_SHELL_CORNER_RADIUS, TAB_STRIP_HEIGHT, TabViewStyle, TabsDesc, TabsState, TabsTokens,
    emit_tab, emit_tabs_strip,
};
use unbound_widgets::title_bar::{TITLE_BAR_HEIGHT, TitleBarChrome};
use unbound_widgets::tree_view::TreeViewTokens;
use unbound_widgets::virtual_grid::{VirtualGridDesc, VirtualGridState, emit_virtual_grid};
use unbound_widgets::virtual_views::{VirtualRowTokens, emit_virtual_row};
use unbound_widgets::{
    ControlState, PointerPhase, SceneCollector, SurfaceContext, SurfaceOverride, SurfaceStyle,
    TextCtx, UiWidget, WidgetCatalogId,
};

/// 构造全部 24 种控件状态组合（阶段 × 聚焦 × 禁用 × 选中）。
fn all_24_states() -> Vec<ControlState> {
    let mut states = Vec::with_capacity(24);
    for phase in [
        PointerPhase::Idle,
        PointerPhase::Hovered,
        PointerPhase::Pressed,
    ] {
        for focused in [false, true] {
            for disabled in [false, true] {
                for selected in [false, true] {
                    states.push(ControlState {
                        phase,
                        focused,
                        focus_visible: focused,
                        disabled,
                        selected,
                    });
                }
            }
        }
    }
    states
}

/// 解析图元的可见填充颜色（`Token::NONE` 或有效透明度 `<= 0.001` 时返回 `None`）。
fn resolve_visible_fill(prim: &GpuPrimitiveInstance, lut: &ThemeLut) -> Option<Color> {
    let opacity = prim.opacity();
    if opacity <= 0.001 {
        return None;
    }
    let raw = u16::try_from(prim.fill_token_or_uv).ok()?;
    let token = Token::new(raw);
    if token == Token::NONE {
        return None;
    }
    let mut color = lut.color(token);
    color.a *= opacity;
    if color.a <= 0.001 { None } else { Some(color) }
}

/// 判断两个 RGBA 颜色在视觉上是否完全同色。
fn colors_match(a: Color, b: Color) -> bool {
    (a.r - b.r).abs() <= 1e-3
        && (a.g - b.g).abs() <= 1e-3
        && (a.b - b.b).abs() <= 1e-3
        && (a.a - b.a).abs() <= 1e-3
}

/// 计算线性 RGB 颜色在 sRGB 感知空间的相对亮度。
fn perceptual_luma(c: Color) -> f32 {
    use unbound_math::color::linear_to_srgb;
    0.2126 * linear_to_srgb(c.r) + 0.7152 * linear_to_srgb(c.g) + 0.0722 * linear_to_srgb(c.b)
}

/// 断言控件输出中不存在显式 `Token::SURFACE` 填充，且不存在覆盖全幅背景的同色实底。
fn assert_no_redundant_surface_background(
    widget_name: &str,
    primitives: &[GpuPrimitiveInstance],
    theme_kind: ThemeKind,
    lut: &ThemeLut,
) {
    let surface_color = lut.color(Token::SURFACE);
    let max_area = primitives
        .iter()
        .map(|p| p.size[0].max(0.0) * p.size[1].max(0.0))
        .fold(0.0_f32, f32::max);

    for (idx, prim) in primitives.iter().enumerate() {
        let Some(fill) = resolve_visible_fill(prim, lut) else {
            continue;
        };
        let raw = u16::try_from(prim.fill_token_or_uv).ok().map(Token::new);
        assert_ne!(
            raw,
            Some(Token::SURFACE),
            "{widget_name} emitted opaque Token::SURFACE at prim[{idx}] in {theme_kind:?}"
        );
        let area = prim.size[0].max(0.0) * prim.size[1].max(0.0);
        if max_area > 0.0 && area >= max_area * 0.85 {
            assert!(
                !colors_match(fill, surface_color),
                "{widget_name} emitted full-bleed Token::SURFACE-matching fill at prim[{idx}] in {theme_kind:?}: fill={fill:?}, surface={surface_color:?}"
            );
        }
    }
}

#[test]
fn class_a_widgets_do_not_emit_opaque_surface_backgrounds_in_dark_and_light() {
    let dark_lut = ThemeLut::from_palette(&win11::dark());
    let light_lut = ThemeLut::from_palette(&win11::light());

    // 校验标准令牌默认背景已归零为 Token::NONE。
    assert_eq!(TabsTokens::standard().strip, Token::NONE);
    assert_eq!(TreeViewTokens::standard().background, Token::NONE);
    assert_eq!(VirtualRowTokens::standard().row, Token::NONE);
    assert_eq!(PropertyGridTokens::standard().background, Token::NONE);

    // 通过目录探针审计 9 个 A 级控件在默认态（Idle）下的所有输出图元。
    let class_a_catalog_ids = [
        WidgetCatalogId::TabView,
        WidgetCatalogId::TreeView,
        WidgetCatalogId::TreeTable,
        WidgetCatalogId::VirtualMasonry,
        WidgetCatalogId::MultiSplit,
        WidgetCatalogId::ItemsView,
        WidgetCatalogId::PropertyGrid,
        WidgetCatalogId::GenericDataTable,
        WidgetCatalogId::TitleBar,
    ];

    for id in class_a_catalog_ids {
        let out = probe_widget(id, ControlState::default());
        assert!(
            !out.primitives.is_empty(),
            "{id:?} must keep its primitive slots"
        );
        assert_no_redundant_surface_background(
            &format!("{id:?}"),
            &out.primitives,
            ThemeKind::Dark,
            &dark_lut,
        );
        assert_no_redundant_surface_background(
            &format!("{id:?}"),
            &out.primitives,
            ThemeKind::Light,
            &light_lut,
        );
    }

    // 显式核验 VirtualGrid 外框填充透明并保留 1px 描边。
    let grid_desc = VirtualGridDesc::new(Rect::new(0.0, 0.0, 480.0, 240.0), 8);
    let grid_state = VirtualGridState::default();
    let grid_out = emit_virtual_grid(1, &grid_desc, &grid_state, ControlState::default(), &[]);
    assert_eq!(
        grid_out.primitives[0].fill_token_or_uv,
        u32::from(Token::NONE.raw())
    );
    assert_eq!(
        grid_out.primitives[0].border_token_or_tex,
        u32::from(Token::CARD_BORDER.raw())
    );
    assert_eq!(grid_out.primitives[0].border_width(), 1.0);
    for (kind, lut) in [(ThemeKind::Dark, &dark_lut), (ThemeKind::Light, &light_lut)] {
        assert_no_redundant_surface_background("VirtualGrid", &grid_out.primitives, kind, lut);
    }

    // 显式核验 TabView::Standard 默认条带背景为透明占位槽位。
    let tabs_desc = TabsDesc::new(Rect::new(0.0, 0.0, 480.0, 36.0), &["Home", "Files"]);
    assert_eq!(tabs_desc.style, TabViewStyle::Standard);
    let tabs_out = emit_tabs_strip(&tabs_desc, &TabsState::default(), TabsTokens::standard());
    assert_eq!(
        tabs_out.primitives[0].fill_token_or_uv,
        u32::from(Token::NONE.raw())
    );
    for (kind, lut) in [(ThemeKind::Dark, &dark_lut), (ThemeKind::Light, &light_lut)] {
        assert_no_redundant_surface_background(
            "TabView::Standard",
            &tabs_out.primitives,
            kind,
            lut,
        );
    }

    // 显式核验 VirtualRow 常态透明、悬停/选中态正常绘制 HOVER 薄纱。
    let row_rect = Rect::new(0.0, 0.0, 320.0, 32.0);
    let row_idle = emit_virtual_row(
        row_rect,
        &[],
        false,
        false,
        VirtualRowTokens::standard(),
        10,
    );
    assert_eq!(
        row_idle.primitives[0].fill_token_or_uv,
        u32::from(Token::NONE.raw())
    );
    for (kind, lut) in [(ThemeKind::Dark, &dark_lut), (ThemeKind::Light, &light_lut)] {
        assert_no_redundant_surface_background("VirtualRow::Idle", &row_idle.primitives, kind, lut);
    }
    let row_hover = emit_virtual_row(row_rect, &[], false, true, VirtualRowTokens::standard(), 10);
    assert_eq!(row_hover.primitives.len(), row_idle.primitives.len());
    assert_eq!(
        row_hover.primitives[0].fill_token_or_uv,
        u32::from(Token::HOVER.raw())
    );
}

#[test]
fn generic_data_table_has_transparent_outer_and_even_rows_with_sunken_zebra_odd_rows() {
    let desc = GenericDataTableDesc::new(
        Rect::new(0.0, 0.0, 480.0, 240.0),
        vec![
            DataColumnSpec::new("name", "Name", 240.0),
            DataColumnSpec::new("size", "Size", 240.0),
        ],
        6,
    );
    let state = GenericDataTableState::new();
    let out = emit_generic_data_table(1, &desc, &state, ControlState::default(), &[]);

    // 外框填充透明且保留 1px 外描边。
    let outer = &out.primitives[0];
    assert_eq!(outer.fill_token_or_uv, u32::from(Token::NONE.raw()));
    assert_eq!(
        outer.border_token_or_tex,
        u32::from(Token::CARD_BORDER.raw())
    );
    assert_eq!(outer.border_width(), 1.0);

    // 偶数行透明（Token::NONE），奇数行保持 SURFACE_SUNKEN 斑马纹，无自嵌套同色叠压。
    let row_base = 2 + desc.columns.len();
    for slot_idx in 0..desc.visible_row_slots {
        let row_prim = &out.primitives[row_base + slot_idx * 2];
        let expected = if slot_idx % 2 == 1 {
            Token::SURFACE_SUNKEN
        } else {
            Token::NONE
        };
        assert_eq!(
            row_prim.fill_token_or_uv,
            u32::from(expected.raw()),
            "unexpected row fill at slot {slot_idx}"
        );
    }

    for (kind, palette) in [
        (ThemeKind::Dark, win11::dark()),
        (ThemeKind::Light, win11::light()),
    ] {
        let lut = ThemeLut::from_palette(&palette);
        assert_no_redundant_surface_background("GenericDataTable", &out.primitives, kind, &lut);
    }
}

#[test]
fn title_bar_chrome_respects_header_bg_transparency_without_surface_fallback() {
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    let rect = Rect::new(0.0, 0.0, 960.0, TITLE_BAR_HEIGHT);
    let theme_set = ThemeSet::standard();

    for kind in [ThemeKind::Dark, ThemeKind::Light] {
        let lut = ThemeLut::from_palette(theme_set.palette(kind));
        assert!(lut.color(Token::HEADER_BG).a <= 0.001);
        assert_eq!(
            TitleBarChrome::resolve_solid_background_token(&lut),
            Token::NONE
        );

        let chrome = TitleBarChrome::new(true).with_theme_lut(&lut);
        let out = chrome.emit_laid_out(1, rect, ControlState::default(), &(), &mut text_ctx);
        assert_eq!(
            out.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(out.primitives[0].opacity(), 0.0);
        assert_no_redundant_surface_background("TitleBarChrome", &out.primitives, kind, &lut);
    }

    // 高对比度主题 HEADER_BG 非透明时正常绘制实色底板。
    let hc_lut = ThemeLut::from_palette(theme_set.palette(ThemeKind::HighContrast));
    assert!(hc_lut.color(Token::HEADER_BG).a > 0.001);
    assert_eq!(
        TitleBarChrome::resolve_solid_background_token(&hc_lut),
        Token::HEADER_BG
    );
    let hc_chrome = TitleBarChrome::new(true).with_theme_lut(&hc_lut);
    let hc_out = hc_chrome.emit_laid_out(1, rect, ControlState::default(), &(), &mut text_ctx);
    assert_eq!(
        hc_out.primitives[0].fill_token_or_uv,
        u32::from(Token::HEADER_BG.raw())
    );
    assert_eq!(hc_out.primitives[0].opacity(), 1.0);
}

#[test]
fn dock_pane_panel_background_has_clear_luminance_step_over_window_surface() {
    assert_eq!(DockTokens::standard().panel, Token::SURFACE_RAISED);

    let tree = DockTree::new(vec![DockTab::new(1, "Explorer")]);
    let pane = tree
        .layout(Rect::new(0.0, 0.0, 400.0, 300.0))
        .remove(0)
        .with_surface_override(SurfaceOverride::Style(SurfaceStyle::Solid));

    for (kind, palette) in [
        (ThemeKind::Dark, win11::dark()),
        (ThemeKind::Light, win11::light()),
    ] {
        let lut = ThemeLut::from_palette(&palette);
        let surface_color = lut.color(Token::SURFACE);
        let out = emit_dock_pane(&pane, DockTokens::standard(), 10);

        let mut collector = SceneCollector::new(0);
        collector.set_surface_context(SurfaceContext {
            theme: kind,
            style: SurfaceStyle::Solid,
            system_transparency_enabled: false,
            ..SurfaceContext::default()
        });
        collector.push(1, out);

        let panel_fill = resolve_visible_fill(&collector.primitives[0], &lut)
            .expect("DockPane solid panel must emit a visible fill");
        assert!(
            !colors_match(panel_fill, surface_color),
            "DockPane panel fill must differ from Token::SURFACE in {kind:?}"
        );
        let delta_luma = (perceptual_luma(panel_fill) - perceptual_luma(surface_color)).abs();
        assert!(
            delta_luma > 0.03,
            "DockPane panel fill must have a clear perceptual luminance step over Token::SURFACE in {kind:?}: delta={delta_luma}"
        );
    }
}

#[test]
fn scroll_containers_are_transparent_by_default_and_preserve_24_state_shape() {
    let dark_lut = ThemeLut::from_palette(&win11::dark());
    let light_lut = ThemeLut::from_palette(&win11::light());

    let sv_default = ScrollViewerDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 132.0));
    let sv_card = sv_default.clone().with_card_chrome(true);
    let sp_default = ScrollPresenterDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 108.0));
    let sp_card = sp_default.clone().with_card_chrome(true);

    // 默认态透明无边框，opt-in 后恢复 CARD_BG / CARD_BORDER 与 1px 描边。
    let sv_out = emit_scroll_viewer(1, &sv_default, ControlState::default());
    assert_eq!(
        sv_out.primitives[0].fill_token_or_uv,
        u32::from(Token::NONE.raw())
    );
    assert_eq!(
        sv_out.primitives[0].border_token_or_tex,
        u32::from(Token::NONE.raw())
    );
    assert_eq!(sv_out.primitives[0].border_width(), 0.0);

    let sv_card_out = emit_scroll_viewer(1, &sv_card, ControlState::default());
    assert_eq!(sv_card_out.primitives.len(), sv_out.primitives.len());
    assert_eq!(
        sv_card_out.primitives[0].fill_token_or_uv,
        u32::from(Token::CARD_BG.raw())
    );
    assert_eq!(
        sv_card_out.primitives[0].border_token_or_tex,
        u32::from(Token::CARD_BORDER.raw())
    );
    assert_eq!(sv_card_out.primitives[0].border_width(), 1.0);

    let sp_out = emit_scroll_presenter(2, &sp_default, ControlState::default());
    assert_eq!(
        sp_out.primitives[0].fill_token_or_uv,
        u32::from(Token::NONE.raw())
    );
    assert_eq!(
        sp_out.primitives[0].border_token_or_tex,
        u32::from(Token::NONE.raw())
    );
    assert_eq!(sp_out.primitives[0].border_width(), 0.0);

    let sp_card_out = emit_scroll_presenter(2, &sp_card, ControlState::default());
    assert_eq!(sp_card_out.primitives.len(), sp_out.primitives.len());
    assert_eq!(
        sp_card_out.primitives[0].fill_token_or_uv,
        u32::from(Token::CARD_BG.raw())
    );
    assert_eq!(
        sp_card_out.primitives[0].border_token_or_tex,
        u32::from(Token::CARD_BORDER.raw())
    );
    assert_eq!(sp_card_out.primitives[0].border_width(), 1.0);

    for (kind, lut) in [(ThemeKind::Dark, &dark_lut), (ThemeKind::Light, &light_lut)] {
        assert_no_redundant_surface_background("ScrollViewer", &sv_out.primitives, kind, lut);
        assert_no_redundant_surface_background("ScrollPresenter", &sp_out.primitives, kind, lut);
    }

    // 24 态恒定图元数（含默认透明态与 opt-in 卡片态）。
    let states = all_24_states();
    assert_eq!(states.len(), 24);
    fn assert_24_state_stable_shape(
        label: &str,
        states: &[ControlState],
        mut count_fn: impl FnMut(ControlState) -> usize,
    ) {
        let counts: Vec<usize> = states.iter().copied().map(&mut count_fn).collect();
        assert!(
            counts.windows(2).all(|w| w[0] == w[1]),
            "{label} violated 24-state stable_shape invariant: {counts:?}"
        );
    }

    assert_24_state_stable_shape("ScrollViewer(default)", &states, |st| {
        emit_scroll_viewer(1, &sv_default, st).primitives.len()
    });
    assert_24_state_stable_shape("ScrollViewer(card_chrome)", &states, |st| {
        emit_scroll_viewer(1, &sv_card, st).primitives.len()
    });
    assert_24_state_stable_shape("ScrollPresenter(default)", &states, |st| {
        emit_scroll_presenter(2, &sp_default, st).primitives.len()
    });
    assert_24_state_stable_shape("ScrollPresenter(card_chrome)", &states, |st| {
        emit_scroll_presenter(2, &sp_card, st).primitives.len()
    });
}

#[test]
fn modified_widgets_preserve_24_state_stable_shape() {
    let states = all_24_states();
    let audited_ids = [
        WidgetCatalogId::TabView,
        WidgetCatalogId::TreeView,
        WidgetCatalogId::TreeTable,
        WidgetCatalogId::VirtualMasonry,
        WidgetCatalogId::MultiSplit,
        WidgetCatalogId::ItemsView,
        WidgetCatalogId::PropertyGrid,
        WidgetCatalogId::GenericDataTable,
        WidgetCatalogId::TitleBar,
        WidgetCatalogId::Dock,
        WidgetCatalogId::ScrollViewer,
        WidgetCatalogId::ScrollPresenter,
    ];

    for id in audited_ids {
        let counts: Vec<usize> = states
            .iter()
            .copied()
            .map(|st| probe_widget(id, st).primitives.len())
            .collect();
        assert!(
            counts.windows(2).all(|w| w[0] == w[1]),
            "{id:?} violated 24-state stable_shape invariant: {counts:?}"
        );
    }

    // 同步校验 VirtualGrid 24 态恒定图元数。
    let grid_desc = VirtualGridDesc::new(Rect::new(0.0, 0.0, 480.0, 240.0), 8);
    let grid_state = VirtualGridState::default();
    let grid_counts: Vec<usize> = states
        .iter()
        .copied()
        .map(|st| {
            emit_virtual_grid(1, &grid_desc, &grid_state, st, &[])
                .primitives
                .len()
        })
        .collect();
    assert!(
        grid_counts.windows(2).all(|w| w[0] == w[1]),
        "VirtualGrid violated 24-state stable_shape invariant: {grid_counts:?}"
    );
}

#[test]
fn shell_chrome_tabs_attached_and_detached_contract_across_dark_and_light_themes() {
    let attached_desc = TabsDesc::new(
        Rect::new(0.0, 0.0, 600.0, TAB_STRIP_HEIGHT),
        &["Home", "Docs", "Settings"],
    )
    .with_style(TabViewStyle::ShellChrome);
    assert!(
        !attached_desc.shell_detached_chrome,
        "ShellChrome must default to attached mode"
    );

    let detached_desc = attached_desc.clone().with_shell_detached_chrome(true);
    let state = TabsState::new(1);

    // 1) 默认 attached 模式回归校验：保留外凹圆角与 CHROME_SURFACE，默认 shell_bottom_divider == false
    //    隐藏局部底线（双线段槽位 opacity 归零以守住 3 图元 stable_shape 与 ADR-0132 透明占位豁免）。
    assert!(
        !attached_desc.shell_bottom_divider,
        "ShellChrome must default to hiding bottom divider"
    );
    let attached_strip =
        emit_tabs_strip(&attached_desc, &state, TabsTokens::for_desc(&attached_desc));
    let active_attached_rect = attached_desc.tab_rect(1, 0.0);
    assert_eq!(attached_strip.primitives.len(), 3);
    assert_eq!(attached_strip.primitives[1].opacity(), 0.0);
    assert_eq!(attached_strip.primitives[2].opacity(), 0.0);

    // 显式启用 shell_bottom_divider(true) 恢复 attached 底边分段分隔线并避让激活标签外凹圆角。
    let attached_divided = attached_desc.clone().with_shell_bottom_divider(true);
    let attached_divided_strip = emit_tabs_strip(
        &attached_divided,
        &state,
        TabsTokens::for_desc(&attached_divided),
    );
    assert_eq!(attached_divided_strip.primitives.len(), 3);
    assert!(
        attached_divided_strip.primitives[1].size[0] < active_attached_rect.origin.x + 1e-3,
        "attached strip left divider must stop before active tab flare"
    );
    assert!(
        attached_divided_strip.primitives[2].opacity() > 0.5,
        "opted-in attached strip must emit visible right divider segment"
    );
    let attached_tab = emit_tab(
        &attached_desc,
        &state,
        1,
        ControlState::default(),
        &[],
        TabsTokens::for_desc(&attached_desc),
    );
    assert_eq!(
        attached_tab.primitives[0].fill_token_or_uv,
        u32::from(Token::CHROME_SURFACE.raw())
    );
    assert_eq!(
        attached_tab.primitives[5].prim_type(),
        PrimType::ConcaveCorner
    );
    assert_eq!(
        attached_tab.primitives[6].prim_type(),
        PrimType::ConcaveCorner
    );
    assert_eq!(attached_tab.primitives[5].opacity(), 1.0);
    assert_eq!(attached_tab.primitives[6].opacity(), 1.0);

    // 2) 无底部横带 detached 模式：默认同样隐藏局部底线（3 图元且双线段 opacity == 0.0），
    //    显式启用 shell_bottom_divider(true) 后完整闭合底边 1px 分隔线。
    assert!(!detached_desc.shell_bottom_divider);
    let detached_tokens = TabsTokens::for_desc(&detached_desc);
    let detached_strip = emit_tabs_strip(&detached_desc, &state, detached_tokens);
    assert_eq!(
        detached_strip.primitives.len(),
        attached_strip.primitives.len()
    );
    assert_eq!(
        detached_strip.primitives[0].fill_token_or_uv,
        u32::from(Token::NONE.raw())
    );
    assert_eq!(detached_strip.primitives[1].opacity(), 0.0);
    assert_eq!(detached_strip.primitives[2].opacity(), 0.0);

    let detached_divided = detached_desc.clone().with_shell_bottom_divider(true);
    let detached_divided_strip = emit_tabs_strip(
        &detached_divided,
        &state,
        TabsTokens::for_desc(&detached_divided),
    );
    assert_eq!(detached_divided_strip.primitives.len(), 3);
    assert_eq!(
        detached_divided_strip.primitives[1].size[0],
        detached_divided.rect.size.x
    );
    assert_eq!(detached_divided_strip.primitives[1].opacity(), 1.0);
    assert_eq!(detached_divided_strip.primitives[2].opacity(), 0.0);

    let detached_tab = emit_tab(
        &detached_desc,
        &state,
        1,
        ControlState::default(),
        &[],
        detached_tokens,
    );
    assert_eq!(detached_tab.primitives.len(), attached_tab.primitives.len());
    assert_eq!(
        detached_tab.primitives[0].radii(),
        [TAB_SHELL_CORNER_RADIUS; 4]
    );
    assert!(
        detached_desc.tab_rect(1, 0.0).max().y <= detached_desc.rect.max().y - 1.0,
        "detached active tab must float above the closed 1px bottom divider"
    );
    assert_eq!(
        detached_tab.primitives[5].prim_type(),
        PrimType::ConcaveCorner
    );
    assert_eq!(
        detached_tab.primitives[6].prim_type(),
        PrimType::ConcaveCorner
    );
    assert_eq!(detached_tab.primitives[5].opacity(), 0.0);
    assert_eq!(detached_tab.primitives[6].opacity(), 0.0);

    // 3) Dark / Light 双主题（含默认调色板与 Win11 调色板）下，detached 选中态实色与窗口底色 SURFACE 清晰区分。
    let themes = ThemeSet::default_set();
    let luts = [
        (
            "default-dark",
            ThemeLut::from_palette(themes.palette(ThemeKind::Dark)),
        ),
        (
            "default-light",
            ThemeLut::from_palette(themes.palette(ThemeKind::Light)),
        ),
        ("win11-dark", ThemeLut::from_palette(&win11::dark())),
        ("win11-light", ThemeLut::from_palette(&win11::light())),
    ];
    for (name, lut) in luts {
        let surface = lut.color(Token::SURFACE);
        let active_color = resolve_visible_fill(&detached_tab.primitives[0], &lut)
            .unwrap_or_else(|| panic!("{name}: detached active tab must emit a visible fill"));
        assert!(
            !colors_match(active_color, surface),
            "{name}: detached active tab color {active_color:?} must differ from Token::SURFACE {surface:?}"
        );
        // 底板占位槽位在双主题下均不可见，不会叠加冗余 SURFACE 底板。
        assert!(
            resolve_visible_fill(&detached_strip.primitives[0], &lut).is_none(),
            "{name}: detached strip background slot must remain transparent"
        );
    }

    // 4) 24 态恒定图元数回归校验。
    let states = all_24_states();
    let counts: Vec<usize> = states
        .iter()
        .copied()
        .map(|st| {
            let tab_state = TabsState::new(usize::from(st.selected));
            emit_tab(&detached_desc, &tab_state, 1, st, &[], detached_tokens)
                .primitives
                .len()
        })
        .collect();
    assert!(
        counts.windows(2).all(|w| w[0] == w[1]),
        "detached ShellChrome violated 24-state stable_shape invariant: {counts:?}"
    );
}
