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

#[test]
fn all_five_migrated_controls_satisfy_concentric_invariants_across_all_scales() {
    use unbound_widgets::autocomplete::{AutoCompleteDesc, emit_autocomplete_with_suggestions};
    use unbound_widgets::combobox::{
        COMBO_ROW, ComboItem, ComboboxDesc, ComboboxState, emit_combobox_popup,
    };
    use unbound_widgets::input_dropdown::{
        InputDropdownDensity, InputDropdownDesc, InputDropdownItem, InputDropdownState,
        emit_input_dropdown,
    };
    use unbound_widgets::menu::{MENU_PANEL_PADDING, MenuDesc, MenuItem, MenuState, emit_menu};
    use unbound_widgets::segmented::{SegmentedDesc, emit_segmented};
    use unbound_widgets::select::{SelectDesc, SelectState};

    let configs = [
        (CornerPreset::Sharp, CornerRadiusScale::Standard),
        (CornerPreset::CssRound, CornerRadiusScale::None),
        (CornerPreset::CssRound, CornerRadiusScale::Compact),
        (CornerPreset::CssRound, CornerRadiusScale::Standard),
        (CornerPreset::CssRound, CornerRadiusScale::Generous),
        (CornerPreset::XiaomiAlive, CornerRadiusScale::Standard),
        (CornerPreset::XiaomiAlive, CornerRadiusScale::Generous),
        (CornerPreset::IosSquircle, CornerRadiusScale::Standard),
        (CornerPreset::IosSquircle, CornerRadiusScale::Generous),
    ];

    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);

    for (preset, scale) in configs {
        let corner_ctx = CornerContext::new(CornerSettings {
            preset,
            radius_scale: scale,
            custom_n: 3.0,
        });
        let eff_n = corner_ctx.settings.effective_n();
        let is_zero =
            matches!(preset, CornerPreset::Sharp) || matches!(scale, CornerRadiusScale::None);
        let scale_factor = corner_ctx.settings.radius_scale.multiplier();
        let overlay_r_outer = if is_zero { 0.0 } else { 8.0 * scale_factor };
        let expected_fb = if is_zero { 0.0 } else { 4.0 * scale_factor };
        let seg_r_outer = if is_zero { 0.0 } else { 4.0 * scale_factor };
        let seg_fb = if is_zero { 0.0 } else { 2.0 * scale_factor };

        let assert_prim_common = |p: &GpuPrimitiveInstance, name: &str| {
            assert!(!p.is_corner_exempt(), "{name} must not set CORNER_EXEMPT");
            assert!(
                (p.corner_n() - eff_n).abs() < 0.05,
                "{name} corner_n mismatch for {preset:?}/{scale:?}"
            );
            if is_zero {
                assert_eq!(
                    f16::unpack_radii(p.corner_radii),
                    [0.0; 4],
                    "{name} must be zero in Sharp/None"
                );
            }
        };

        // 1. ComboBox (gap = (4.0, 4.0))
        {
            let desc = ComboboxDesc::new(
                Rect::new(20.0, 20.0, 200.0, 32.0),
                vec![
                    ComboItem::new("a", "Alpha"),
                    ComboItem::new("b", "Beta"),
                    ComboItem::new("c", "Gamma"),
                ],
            );
            let popup = desc.popup_rect(viewport);
            let mut state = ComboboxState::new(&desc);
            state.open(&desc);
            let mut collector = SceneCollector::default();
            collector.set_corner_context(corner_ctx);
            collector.push(
                0xCB11,
                emit_combobox_popup(&desc, &state, popup, None, &mut []),
            );
            let mut rows: Vec<_> = collector
                .primitives
                .iter()
                .filter(|p| (p.size[1] - COMBO_ROW).abs() < 0.01 && p.size[0] > 150.0)
                .collect();
            rows.sort_by(|a, b| a.local_pos[1].total_cmp(&b.local_pos[1]));
            assert_eq!(rows.len(), 3);
            assert_prim_common(rows[0], "combobox first");
            assert_prim_common(rows[1], "combobox middle");
            assert_prim_common(rows[2], "combobox last");
            assert_eq!(f16::unpack_radii(rows[1].corner_radii), [expected_fb; 4]);
            if !is_zero {
                let bound = (overlay_r_outer - 4.0).max(0.0);
                let top = f16::unpack_radii(rows[0].corner_radii);
                assert!(top[0] <= bound + 0.05 && top[1] <= bound + 0.05);
            }
        }

        // 2. InputDropdown (Compact)
        {
            let desc = InputDropdownDesc::new(Rect::new(40.0, 40.0, 260.0, 32.0), viewport)
                .with_density(InputDropdownDensity::Compact)
                .with_items(vec![
                    InputDropdownItem::new("1", "One"),
                    InputDropdownItem::new("2", "Two"),
                    InputDropdownItem::new("3", "Three"),
                ])
                .with_selected_index(Some(0));
            let mut collector = SceneCollector::default();
            collector.set_corner_context(corner_ctx);
            let mut state = InputDropdownState::new();
            state.open = true;
            collector.push(0x1D11, emit_input_dropdown(0x1D11, &desc, &mut state));
            let row_h = (desc.row_height - 2.0).max(1.0);
            let mut rows: Vec<_> = collector
                .primitives
                .iter()
                .filter(|p| (p.size[1] - row_h).abs() < 0.01 && p.size[0] > 180.0)
                .collect();
            rows.sort_by(|a, b| a.local_pos[1].total_cmp(&b.local_pos[1]));
            assert_eq!(rows.len(), 3);
            assert_prim_common(rows[0], "input_dropdown first");
            assert_prim_common(rows[1], "input_dropdown middle");
            assert_eq!(f16::unpack_radii(rows[1].corner_radii), [expected_fb; 4]);
        }

        // 2b. Autocomplete (delegates to InputDropdown)
        {
            let desc = AutoCompleteDesc::new(Rect::new(20.0, 20.0, 220.0, 32.0), "a", 3)
                .with_suggestions(vec!["alpha".into(), "beta".into(), "gamma".into()], true);
            let mut collector = SceneCollector::default();
            collector.set_corner_context(corner_ctx);
            let out = emit_autocomplete_with_suggestions(
                0xAC11,
                &desc,
                unbound_widgets::ControlState::default(),
                Some(0),
                &[],
                &[],
            );
            let row_h = out.overlays[0].primitives[0].size[1];
            collector.push(0xAC11, out);
            let mut rows: Vec<_> = collector
                .primitives
                .iter()
                .filter(|p| (p.size[1] - row_h).abs() < 0.01 && p.size[0] > 180.0)
                .collect();
            rows.sort_by(|a, b| a.local_pos[1].total_cmp(&b.local_pos[1]));
            assert_eq!(rows.len(), 3);
            assert_prim_common(rows[0], "autocomplete first");
            assert_prim_common(rows[1], "autocomplete middle");
            assert_eq!(f16::unpack_radii(rows[1].corner_radii), [expected_fb; 4]);
        }

        // 3. Menu (ContextMenu)
        {
            let mut desc = MenuDesc::context_menu(
                Rect::new(40.0, 40.0, 220.0, 0.0),
                vec![
                    MenuItem::action("Cut"),
                    MenuItem::action("Copy"),
                    MenuItem::action("Paste"),
                ],
            );
            desc.rect.size.y = desc.content_height();
            let mut collector = SceneCollector::default();
            collector.set_corner_context(corner_ctx);
            let (out, _) = emit_menu(
                0x4E11,
                1,
                &desc,
                &MenuState::new(),
                unbound_widgets::ControlState::default(),
            );
            collector.push(0x4E11, out);
            let pill_w = 220.0 - MENU_PANEL_PADDING * 2.0;
            let mut pills: Vec<_> = collector
                .primitives
                .iter()
                .filter(|p| (p.size[0] - pill_w).abs() < 0.01 && p.size[1] > 20.0)
                .collect();
            pills.sort_by(|a, b| a.local_pos[1].total_cmp(&b.local_pos[1]));
            assert_eq!(pills.len(), 3);
            assert_prim_common(pills[0], "menu first");
            assert_prim_common(pills[1], "menu middle");
            assert_eq!(f16::unpack_radii(pills[1].corner_radii), [expected_fb; 4]);
        }

        // 4. Select (delegates to Menu)
        {
            let select_desc = SelectDesc::new(
                Rect::new(20.0, 20.0, 200.0, 32.0),
                vec!["One".into(), "Two".into(), "Three".into()],
            );
            let mut select_state = SelectState::new();
            select_state.selected = Some(0);
            let menu_desc = select_desc.menu(&select_state, viewport);
            let mut collector = SceneCollector::default();
            collector.set_corner_context(corner_ctx);
            let (out, _) = emit_menu(
                0x5E21,
                1,
                &menu_desc,
                &MenuState::new(),
                unbound_widgets::ControlState::default(),
            );
            collector.push(0x5E21, out);
            let pill_w = menu_desc.rect.width() - MENU_PANEL_PADDING * 2.0;
            let mut pills: Vec<_> = collector
                .primitives
                .iter()
                .filter(|p| (p.size[0] - pill_w).abs() < 0.01 && p.size[1] > 20.0)
                .collect();
            pills.sort_by(|a, b| a.local_pos[1].total_cmp(&b.local_pos[1]));
            assert_eq!(pills.len(), 3);
            assert_prim_common(pills[0], "select first");
            assert_prim_common(pills[1], "select middle");
            assert_eq!(f16::unpack_radii(pills[1].corner_radii), [expected_fb; 4]);
        }

        // 5. Segmented (inset = 2.0, frame = 4.0)
        {
            let desc = SegmentedDesc::new(
                Rect::new(0.0, 0.0, 300.0, 32.0),
                &["Light", "Dark", "System"],
            )
            .with_selected(0);
            let mut collector = SceneCollector::default();
            collector.set_corner_context(corner_ctx);
            collector.push(
                0x5E31,
                emit_segmented(0x5E31, &desc, unbound_widgets::ControlState::default()),
            );
            let seg_h = desc.segment_rect(0).size.y;
            let find_slot_and_outline = |idx: usize| {
                let x = desc.segment_rect(idx).origin.x;
                let pos = collector
                    .primitives
                    .iter()
                    .position(|p| {
                        (p.local_pos[0] - x).abs() < 0.01 && (p.size[1] - seg_h).abs() < 0.01
                    })
                    .expect("segmented slot prim must exist");
                let slot = &collector.primitives[pos];
                let outline = &collector.primitives[pos + 1];
                (slot, outline)
            };
            let (first, first_outline) = find_slot_and_outline(0);
            let (middle, middle_outline) = find_slot_and_outline(1);
            let (last, last_outline) = find_slot_and_outline(2);
            assert_prim_common(first, "segmented first");
            assert_prim_common(middle, "segmented middle");
            assert_prim_common(last, "segmented last");
            assert_prim_common(first_outline, "segmented first outline");
            assert_prim_common(middle_outline, "segmented middle outline");
            assert_prim_common(last_outline, "segmented last outline");
            assert_eq!(f16::unpack_radii(middle.corner_radii), [seg_fb; 4]);
            if !is_zero {
                let expected_edge = (seg_r_outer - 2.0).max(0.0);
                let r_first = f16::unpack_radii(first.corner_radii);
                let r_last = f16::unpack_radii(last.corner_radii);
                assert_eq!(
                    r_first,
                    [expected_edge, seg_fb, seg_fb, expected_edge],
                    "segmented first slot radii mismatch for {preset:?}/{scale:?}"
                );
                assert_eq!(
                    r_last,
                    [seg_fb, expected_edge, expected_edge, seg_fb],
                    "segmented last slot radii mismatch for {preset:?}/{scale:?}"
                );
                // 验证外扩描边严格在已结算内层圆角上叠加 expand（消除 Generous 4.0 vs 5.0 与 Compact 2.5 vs 2.0 偏差）。
                let expand = (first_outline.size[0] - first.size[0]) * 0.5;
                let expected_outline = |inner: [f32; 4]| inner.map(|r| r + expand);
                assert_eq!(
                    f16::unpack_radii(first_outline.corner_radii),
                    expected_outline(r_first),
                    "segmented first outline mismatch for {preset:?}/{scale:?}"
                );
                assert_eq!(
                    f16::unpack_radii(middle_outline.corner_radii),
                    expected_outline([seg_fb; 4]),
                    "segmented middle outline mismatch for {preset:?}/{scale:?}"
                );
                assert_eq!(
                    f16::unpack_radii(last_outline.corner_radii),
                    expected_outline(r_last),
                    "segmented last outline mismatch for {preset:?}/{scale:?}"
                );
            }
        }
    }
}
