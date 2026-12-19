//! 向内同心圆角容器几何栈与单次结算集成测试（#2346）。

use unbound_gpu::data::{GpuClipNode, GpuPrimitiveInstance};
use unbound_math::{Rect, f16};
use unbound_theme::{CornerContext, CornerPreset, CornerRadiusScale, CornerSettings, Token};
use unbound_widgets::draw_list::{Draw2dCommand, emit_draw_list};
use unbound_widgets::{SceneCollector, primitive};

#[test]
fn gpu_abi_sizes_remain_unchanged() {
    assert_eq!(core::mem::size_of::<GpuPrimitiveInstance>(), 64);
    assert_eq!(core::mem::size_of::<GpuClipNode>(), 80);
}

#[test]
fn container_stack_is_orthogonal_to_clip_stack_and_balances_with_closure_and_guard() {
    let mut collector = SceneCollector::default();
    collector.set_corner_context(CornerContext::new(CornerSettings {
        preset: CornerPreset::XiaomiAlive,
        radius_scale: CornerRadiusScale::Generous,
        custom_n: 3.0,
    }));

    let outer = Rect::new(10.0, 20.0, 200.0, 100.0);
    let clip_rect = Rect::new(0.0, 0.0, 120.0, 80.0);

    // 交错 push/pop 裁剪栈与容器圆角栈，二者互不干扰
    let _clip = collector.push_clip(
        GpuClipNode::from_aabb(clip_rect.to_min_max_array()),
        clip_rect,
    );
    let scope = collector.push_container_corner(outer, [8.0; 4]);
    assert_eq!(scope.scaled_radii, [12.0; 4]);
    assert_eq!(collector.current_container_corner(), Some(scope));

    collector.pop_clip();
    assert_eq!(collector.current_container_corner(), Some(scope));

    // Closure 嵌套作用域对称入栈/出栈
    collector.with_container_corner(Rect::new(14.0, 24.0, 192.0, 92.0), [4.0; 4], |c| {
        let inner = c
            .current_container_corner()
            .expect("inner container scope must be active");
        assert_eq!(inner.scaled_radii, [6.0; 4]);
    });
    assert_eq!(collector.current_container_corner(), Some(scope));

    // RAII Guard 析构自动出栈
    {
        let guard = collector.container_corner_guard(Rect::new(20.0, 30.0, 80.0, 40.0), [6.0; 4]);
        let guarded = guard
            .current_container_corner()
            .expect("guard scope must be active");
        assert_eq!(guarded.scaled_radii, [9.0; 4]);
    }
    assert_eq!(collector.current_container_corner(), Some(scope));

    // reset 清空容器栈
    collector.reset(1);
    assert_eq!(collector.current_container_corner(), None);
}

#[test]
fn single_settlement_avoids_double_scaling_preserves_curvature_and_never_sets_exempt() {
    let mut collector = SceneCollector::default();
    let corner_ctx = CornerContext::new(CornerSettings {
        preset: CornerPreset::IosSquircle,
        radius_scale: CornerRadiusScale::Generous,
        custom_n: 3.0,
    });
    collector.set_corner_context(corner_ctx);

    let outer = Rect::new(0.0, 0.0, 200.0, 100.0);
    let first_item = Rect::new(3.0, 3.0, 194.0, 28.0);
    let middle_item = Rect::new(3.0, 36.0, 194.0, 28.0);

    collector.with_container_corner(outer, [8.0; 4], |c| {
        // 贴角首项：R_outer_scaled = 8 * 1.5 = 12.0，gap = (3, 3) => TL/TR = 9.0，BL/BR 回退 4 * 1.5 = 6.0
        let mut first_prim = primitive::surface(first_item, 4.0, Token::ACCENT, 10);
        c.apply_concentric_inner_to_primitive(&mut first_prim, [4.0; 4]);
        assert!(!first_prim.is_corner_exempt());
        assert_eq!(
            f16::unpack_radii(first_prim.corner_radii),
            [9.0, 9.0, 6.0, 6.0]
        );
        assert!((first_prim.corner_n() - corner_ctx.settings.effective_n()).abs() < 0.05);

        // 非贴角中间项：四角全部回退至缩放后的 fallback [6.0; 4]
        let mut mid_prim = primitive::surface(middle_item, 4.0, Token::ACCENT, 11);
        c.apply_concentric_inner_to_primitive(&mut mid_prim, [4.0; 4]);
        assert!(!mid_prim.is_corner_exempt());
        assert_eq!(f16::unpack_radii(mid_prim.corner_radii), [6.0; 4]);
        assert!((mid_prim.corner_n() - corner_ctx.settings.effective_n()).abs() < 0.05);
    });

    // Sharp / None 档位强制归零
    collector.set_corner_context(CornerContext::new(CornerSettings {
        preset: CornerPreset::Sharp,
        radius_scale: CornerRadiusScale::Standard,
        custom_n: 3.0,
    }));
    collector.with_container_corner(outer, [8.0; 4], |c| {
        let mut sharp_prim = primitive::surface(first_item, 4.0, Token::ACCENT, 12);
        c.apply_concentric_inner_to_primitive(&mut sharp_prim, [4.0; 4]);
        assert_eq!(f16::unpack_radii(sharp_prim.corner_radii), [0.0; 4]);
    });
}

#[test]
fn draw_list_solid_rect_rgba_radii_emits_independent_corners_and_clamps_invalid_values() {
    let cmds = vec![Draw2dCommand::solid_rect_rgba_radii(
        Rect::new(4.0, 8.0, 60.0, 30.0),
        [10, 20, 30, 255],
        [5.0, -2.0, f32::NAN, 9.0],
    )];
    let out = emit_draw_list(Rect::new(0.0, 0.0, 100.0, 100.0), &cmds, 100, false);
    assert_eq!(out.primitives.len(), 1);
    assert_eq!(
        f16::unpack_radii(out.primitives[0].corner_radii),
        [5.0, 0.0, 0.0, 9.0]
    );
}

#[test]
fn combobox_popup_rows_follow_concentric_invariants_across_scales() {
    use unbound_widgets::combobox::{
        COMBO_PADDING, COMBO_ROW, ComboItem, ComboboxDesc, ComboboxState, emit_combobox_popup,
    };

    let items = vec![
        ComboItem::new("a", "Alpha"),
        ComboItem::new("b", "Beta"),
        ComboItem::new("c", "Gamma"),
    ];
    let desc = ComboboxDesc::new(Rect::new(20.0, 20.0, 200.0, 32.0), items);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let popup = desc.popup_rect(viewport);
    let mut state = ComboboxState::new(&desc);
    state.open(&desc);
    assert_eq!(COMBO_PADDING, 4.0);

    let cases = [
        (CornerPreset::Sharp, CornerRadiusScale::Standard, 0.0, 0.0),
        (CornerPreset::CssRound, CornerRadiusScale::None, 0.0, 0.0),
        (CornerPreset::CssRound, CornerRadiusScale::Compact, 2.0, 3.0),
        (
            CornerPreset::CssRound,
            CornerRadiusScale::Standard,
            4.0,
            4.0,
        ),
        (
            CornerPreset::XiaomiAlive,
            CornerRadiusScale::Generous,
            8.0,
            6.0,
        ),
    ];

    for (preset, scale, expected_edge, expected_fallback) in cases {
        let corner_ctx = CornerContext::new(CornerSettings {
            preset,
            radius_scale: scale,
            custom_n: 3.0,
        });
        let mut collector = SceneCollector::default();
        collector.set_corner_context(corner_ctx);
        let out = emit_combobox_popup(&desc, &state, popup, None, &mut []);
        collector.push(0xCB01, out);

        // 筛选出 3 个行底板图元（按 y 坐标排序：首、中、尾）
        let mut rows: Vec<_> = collector
            .primitives
            .iter()
            .filter(|p| (p.size[1] - COMBO_ROW).abs() < 0.01 && p.size[0] > 150.0)
            .collect();
        rows.sort_by(|a, b| a.local_pos[1].total_cmp(&b.local_pos[1]));
        assert_eq!(rows.len(), 3, "expected 3 combobox row background prims");

        for row in &rows {
            assert!(!row.is_corner_exempt());
            assert!(
                (row.corner_n() - corner_ctx.settings.effective_n()).abs() < 0.05,
                "expected effective_n preserved for {preset:?}/{scale:?}"
            );
        }
        assert_eq!(
            f16::unpack_radii(rows[0].corner_radii),
            [
                expected_edge,
                expected_edge,
                expected_fallback,
                expected_fallback
            ]
        );
        assert_eq!(
            f16::unpack_radii(rows[1].corner_radii),
            [expected_fallback; 4]
        );
        assert_eq!(
            f16::unpack_radii(rows[2].corner_radii),
            [
                expected_fallback,
                expected_fallback,
                expected_edge,
                expected_edge
            ]
        );
    }
}

#[test]
fn input_dropdown_compact_and_comfortable_avoid_degeneration_across_scales() {
    use unbound_widgets::input_dropdown::{
        InputDropdownDensity, InputDropdownDesc, InputDropdownItem, InputDropdownState,
        emit_input_dropdown,
    };

    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let anchor = Rect::new(40.0, 40.0, 260.0, 32.0);
    let items = vec![
        InputDropdownItem::new("1", "One"),
        InputDropdownItem::new("2", "Two"),
        InputDropdownItem::new("3", "Three"),
    ];

    let density_cases = [
        // (density, standard TL/TR, generous TL/TR, standard fallback, generous fallback)
        (InputDropdownDensity::Compact, 5.0, 9.0, 4.0, 6.0),
        (InputDropdownDensity::Comfortable, 3.0, 7.0, 4.0, 6.0),
    ];

    for (density, std_top, gen_top, std_fb, gen_fb) in density_cases {
        let desc = InputDropdownDesc::new(anchor, viewport)
            .with_density(density)
            .with_items(items.clone())
            .with_selected_index(Some(0));

        for (preset, scale, exp_top, exp_fb) in [
            (CornerPreset::Sharp, CornerRadiusScale::Standard, 0.0, 0.0),
            (
                CornerPreset::CssRound,
                CornerRadiusScale::Standard,
                std_top,
                std_fb,
            ),
            (
                CornerPreset::IosSquircle,
                CornerRadiusScale::Generous,
                gen_top,
                gen_fb,
            ),
        ] {
            let corner_ctx = CornerContext::new(CornerSettings {
                preset,
                radius_scale: scale,
                custom_n: 3.0,
            });
            let mut collector = SceneCollector::default();
            collector.set_corner_context(corner_ctx);
            let mut state = InputDropdownState::new();
            state.open = true;
            let out = emit_input_dropdown(0x1D01, &desc, &mut state);
            collector.push(0x1D01, out);

            let row_h = (desc.row_height - 2.0).max(1.0);
            let mut rows: Vec<_> = collector
                .primitives
                .iter()
                .filter(|p| (p.size[1] - row_h).abs() < 0.01 && p.size[0] > 180.0)
                .collect();
            rows.sort_by(|a, b| a.local_pos[1].total_cmp(&b.local_pos[1]));
            assert_eq!(rows.len(), 3, "expected 3 dropdown rows for {density:?}");

            assert!(!rows[0].is_corner_exempt());
            assert_eq!(
                f16::unpack_radii(rows[0].corner_radii),
                [exp_top, exp_top, exp_fb, exp_fb],
                "first row radii mismatch for {density:?} {preset:?}/{scale:?}"
            );
            assert_eq!(
                f16::unpack_radii(rows[1].corner_radii),
                [exp_fb; 4],
                "middle row must fall back for {density:?} {preset:?}/{scale:?}"
            );
            assert!((rows[0].corner_n() - corner_ctx.settings.effective_n()).abs() < 0.05);
        }
    }
}

#[test]
fn autocomplete_live_overlay_uses_single_settled_concentric_corners() {
    use unbound_widgets::autocomplete::{AutoCompleteDesc, emit_autocomplete_with_suggestions};

    let desc = AutoCompleteDesc::new(Rect::new(20.0, 20.0, 220.0, 32.0), "a", 3)
        .with_suggestions(vec!["alpha".into(), "beta".into(), "gamma".into()], true);

    let corner_ctx = CornerContext::new(CornerSettings {
        preset: CornerPreset::IosSquircle,
        radius_scale: CornerRadiusScale::Generous,
        custom_n: 3.0,
    });
    let mut collector = SceneCollector::default();
    collector.set_corner_context(corner_ctx);
    let out = emit_autocomplete_with_suggestions(
        0xAC01,
        &desc,
        unbound_widgets::ControlState::default(),
        Some(0),
        &[],
        &[],
    );
    let row_h = out.overlays[0].primitives[0].size[1];
    collector.push(0xAC01, out);

    let mut rows: Vec<_> = collector
        .primitives
        .iter()
        .filter(|p| (p.size[1] - row_h).abs() < 0.01 && p.size[0] > 180.0)
        .collect();
    rows.sort_by(|a, b| a.local_pos[1].total_cmp(&b.local_pos[1]));
    assert_eq!(rows.len(), 3);
    assert!(!rows[0].is_corner_exempt());
    assert!((rows[0].corner_n() - corner_ctx.settings.effective_n()).abs() < 0.05);
    // 非贴角中间项应回退到缩放后的 fallback = 4.0 * 1.5 = 6.0
    assert_eq!(f16::unpack_radii(rows[1].corner_radii), [6.0; 4]);
    // 首项顶角应大于回退值或等于 `12.0 - max(gap_h, gap_v)`
    let top_r = f16::unpack_radii(rows[0].corner_radii);
    assert_eq!(top_r[0], top_r[1]);
    assert!(top_r[0] > 6.0 && top_r[0] <= 12.0);
}

#[test]
fn menu_context_menu_and_select_follow_concentric_invariants() {
    use unbound_widgets::menu::{MENU_PANEL_PADDING, MenuDesc, MenuItem, MenuState, emit_menu};
    use unbound_widgets::select::{SelectDesc, SelectState};

    assert_eq!(MENU_PANEL_PADDING, 4.0);
    let items = vec![
        MenuItem::action("Cut"),
        MenuItem::action("Copy"),
        MenuItem::action("Paste"),
    ];
    let state = MenuState::new();

    // 1. ContextMenu (panel_padding=4.0, item pill inset_y=2.0 => gap=(4.0, 6.0))
    let mut ctx_desc = MenuDesc::context_menu(Rect::new(40.0, 40.0, 220.0, 0.0), items.clone());
    ctx_desc.rect.size.y = ctx_desc.content_height();

    for (preset, scale, exp_top, exp_fb) in [
        (CornerPreset::Sharp, CornerRadiusScale::Standard, 0.0, 0.0),
        (
            CornerPreset::CssRound,
            CornerRadiusScale::Standard,
            2.0,
            4.0,
        ),
        (
            CornerPreset::XiaomiAlive,
            CornerRadiusScale::Generous,
            6.0,
            6.0,
        ),
    ] {
        let corner_ctx = CornerContext::new(CornerSettings {
            preset,
            radius_scale: scale,
            custom_n: 3.0,
        });
        let mut collector = SceneCollector::default();
        collector.set_corner_context(corner_ctx);
        let (out, _) = emit_menu(
            0x4E01,
            1,
            &ctx_desc,
            &state,
            unbound_widgets::ControlState::default(),
        );
        collector.push(0x4E01, out);

        let pill_w = 220.0 - MENU_PANEL_PADDING * 2.0;
        let mut pills: Vec<_> = collector
            .primitives
            .iter()
            .filter(|p| (p.size[0] - pill_w).abs() < 0.01 && p.size[1] > 20.0)
            .collect();
        pills.sort_by(|a, b| a.local_pos[1].total_cmp(&b.local_pos[1]));
        assert_eq!(pills.len(), 3, "expected 3 context menu item pills");
        assert!(!pills[0].is_corner_exempt());
        assert_eq!(
            f16::unpack_radii(pills[0].corner_radii),
            [exp_top, exp_top, exp_fb, exp_fb]
        );
        assert_eq!(f16::unpack_radii(pills[1].corner_radii), [exp_fb; 4]);
        assert!((pills[0].corner_n() - corner_ctx.settings.effective_n()).abs() < 0.05);
    }

    // 2. SelectDesc::menu (委托 MenuDesc::new, panel_padding=0.0 => gap=(4.0, 2.0))
    let select_desc = SelectDesc::new(
        Rect::new(20.0, 20.0, 200.0, 32.0),
        vec!["One".into(), "Two".into(), "Three".into()],
    );
    let mut select_state = SelectState::new();
    select_state.selected = Some(0);
    let menu_desc = select_desc.menu(&select_state, Rect::new(0.0, 0.0, 800.0, 600.0));
    let mut collector = SceneCollector::default();
    collector.set_corner_context(CornerContext::new(CornerSettings {
        preset: CornerPreset::XiaomiAlive,
        radius_scale: CornerRadiusScale::Generous,
        custom_n: 3.0,
    }));
    let (out, _) = emit_menu(
        0x5E01,
        1,
        &menu_desc,
        &state,
        unbound_widgets::ControlState::default(),
    );
    collector.push(0x5E01, out);

    let pill_w = menu_desc.rect.width() - MENU_PANEL_PADDING * 2.0;
    let mut pills: Vec<_> = collector
        .primitives
        .iter()
        .filter(|p| (p.size[0] - pill_w).abs() < 0.01 && p.size[1] > 20.0)
        .collect();
    pills.sort_by(|a, b| a.local_pos[1].total_cmp(&b.local_pos[1]));
    assert_eq!(pills.len(), 3, "expected 3 select menu item pills");
    // R_outer = 12.0, gap = (4.0, 2.0) => max(gap) = 4.0 => 8.0, fallback = 6.0
    assert_eq!(
        f16::unpack_radii(pills[0].corner_radii),
        [8.0, 8.0, 6.0, 6.0]
    );
    assert_eq!(f16::unpack_radii(pills[1].corner_radii), [6.0; 4]);
}
