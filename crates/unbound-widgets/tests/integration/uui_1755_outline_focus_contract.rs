//! Spec #1755（ADR-0124）独立黑盒契约与回归测试：`unbound-widgets` 无头 `Scene` 图元输出接缝。
//!
//! 仅通过 `unbound-widgets` 与 `unbound-theme` 公开 API 验证：
//! 1. 不同外框主宽度（`1.0 / 2.0 / 4.0px` 与超界钳制 `0.2 -> 1.0`, `9.0 -> 4.0`, `NaN -> 2.0`）及
//!    外扩间距（`0.0 / 2.0 / 4.0px` 与超界钳制）在无头 `SceneCollector` 中的图元几何输出；
//! 2. 多种 `CornerSettings` 组合（`Sharp`、`RadiusScale::None`、`XiaomiAlive`、`Generous`）及
//!    `inner_radius == 0.0` 下的严格同心圆角归零、外扩与超椭圆曲率 `n` 继承；
//! 3. 选中外框（单层强调色 `1.0x`）、轻焦点外框（`0.75x`）与焦点环（双层高对比度 `SubElement::FocusRing`）
//!    的双轨语义隔离及 `FocusVisualPolicy`（`Auto` / `Always` / `Never`）显隐边界；
//! 4. 切换外框宽度与外扩间距前后的零布局重排不变量。

use unbound_gpu::data::{GpuPrimitiveInstance, PrimFlags, PrimType, SubElement};
use unbound_icons::FluentIcon;
use unbound_input::{FocusVisualPolicy, Router};
use unbound_math::{Rect, f16_to_f32, f32_to_f16};
use unbound_theme::{
    CornerContext, CornerPreset, CornerRadiusScale, CornerSettings, OutlineSettings, ThemeState,
    Token,
};
use unbound_widgets::switch::emit_switch;
use unbound_widgets::{
    ControlState, FeatureCardDesc, FocusVisualMargin, FocusVisualSpec, ItemsViewDesc,
    OutlineWidthRole, SceneCollector, SwitchDesc, SwitchTokens, WidgetOutput,
    concentric_outset_radius, emit_feature_card, emit_items_view, outset_outline_from_theme,
    outset_outline_radii_from_theme, resolve_concentric_outset_radii,
};

fn sub_element_of(prim: &GpuPrimitiveInstance) -> u32 {
    (prim.prim_type_and_flags >> 16) & u32::from(PrimFlags::SUB_ELEMENT_MASK.0)
}

fn approx_eq(actual: f32, expected: f32, tol: f32, label: &str) {
    assert!(
        (actual - expected).abs() <= tol,
        "{label}: expected {expected} (±{tol}), got {actual}"
    );
}

#[test]
fn outset_outline_and_focus_ring_scale_across_widths_clamps_and_gaps() {
    let width_cases: &[(f32, f32)] = &[
        (1.0, 1.0),
        (2.0, 2.0),
        (4.0, 4.0),
        (0.2, 1.0),
        (9.0, 4.0),
        (f32::NAN, 2.0),
    ];
    let gap_cases: &[(f32, f32)] = &[(0.0, 0.0), (2.0, 2.0), (4.0, 4.0), (-1.5, 0.0), (9.0, 4.0)];

    let items_desc = ItemsViewDesc::new(Rect::new(24.0, 32.0, 320.0, 120.0), 6)
        .grid(3)
        .selected(2);
    let item_rect = items_desc.item_rect(2).expect("selected item 2 rect");
    let switch_desc = SwitchDesc::new(Rect::new(24.0, 180.0, 96.0, 28.0), "Option");
    let focused_state = ControlState {
        focused: true,
        focus_visible: true,
        ..ControlState::default()
    };

    for &(raw_w, expected_w) in width_cases {
        for &(raw_g, expected_g) in gap_cases {
            let mut theme = ThemeState::default();
            let _ = theme.set_outline_settings(OutlineSettings {
                primary_width: raw_w,
                outset_gap: raw_g,
            });
            let metrics = theme.outline_metrics();
            approx_eq(
                metrics.selection_outline_width,
                expected_w,
                1e-4,
                "clamped primary width",
            );
            approx_eq(metrics.outset_gap, expected_g, 1e-4, "clamped outset gap");

            let mut collector = SceneCollector::new(1);
            collector.set_outline_from_theme(&theme);
            collector.push(10, emit_items_view(10, &items_desc, focused_state, &mut []));
            collector.push(
                20,
                emit_switch(
                    20,
                    &switch_desc,
                    focused_state,
                    &[],
                    SwitchTokens::standard(),
                ),
            );

            // 1. ItemsView 选中外框（单层 Token::PRIMARY）精确遵循钳制后的主宽度与外扩间距。
            let items_span = collector.span(10).expect("items span");
            let selected_outline = items_span[1 + 2 * 2 + 1];
            let expand = expected_g + expected_w;
            assert_eq!(selected_outline.prim_type(), PrimType::Stroke);
            assert_eq!(
                selected_outline.border_token_or_tex,
                u32::from(Token::PRIMARY.raw())
            );
            approx_eq(
                f16_to_f32(selected_outline.border_width),
                expected_w,
                0.02,
                "selection outline stroke width",
            );
            approx_eq(selected_outline.opacity(), 1.0, 0.01, "selection opacity");
            approx_eq(
                selected_outline.local_pos[0],
                item_rect.origin.x - expand,
                1e-3,
                "selection outline x",
            );
            approx_eq(
                selected_outline.local_pos[1],
                item_rect.origin.y - expand,
                1e-3,
                "selection outline y",
            );
            approx_eq(
                selected_outline.size[0],
                item_rect.size.x + expand * 2.0,
                1e-3,
                "selection outline w",
            );
            approx_eq(
                selected_outline.size[1],
                item_rect.size.y + expand * 2.0,
                1e-3,
                "selection outline h",
            );

            // 2. Switch 焦点环（双层 SubElement::FocusRing）按缩放倍率与外扩间距同步伸缩。
            let scale = expected_w / 2.0;
            let expected_outer_w = 2.0 * scale;
            let expected_inner_w = 1.0 * scale;
            let (outset_x, outset_y) = FocusVisualMargin::Composite.outset_with_metrics(metrics);
            approx_eq(
                outset_x,
                4.0 + expected_outer_w + expected_inner_w + expected_g,
                1e-4,
                "composite focus outset x",
            );
            approx_eq(
                outset_y,
                expected_outer_w + expected_inner_w + expected_g,
                1e-4,
                "composite focus outset y",
            );

            let switch_adorner = collector
                .focus_adorner_span(20)
                .expect("switch focus adorner");
            assert_eq!(switch_adorner.len(), 2);
            let inner_ring = switch_adorner[0];
            let outer_ring = switch_adorner[1];
            assert_eq!(sub_element_of(&inner_ring), SubElement::FocusRing as u32);
            assert_eq!(sub_element_of(&outer_ring), SubElement::FocusRing as u32);
            assert_eq!(
                inner_ring.border_token_or_tex as u16,
                Token::FOCUS_RING_INNER.raw()
            );
            assert_eq!(
                outer_ring.border_token_or_tex as u16,
                Token::FOCUS_RING.raw()
            );
            approx_eq(
                f16_to_f32(inner_ring.border_width),
                expected_inner_w,
                0.02,
                "focus ring inner stroke",
            );
            approx_eq(
                f16_to_f32(outer_ring.border_width),
                expected_outer_w,
                0.02,
                "focus ring outer stroke",
            );
            approx_eq(
                outer_ring.local_pos[0],
                switch_desc.rect.origin.x - outset_x,
                1e-3,
                "focus ring outer x",
            );
            approx_eq(
                outer_ring.local_pos[1],
                switch_desc.rect.origin.y - outset_y,
                1e-3,
                "focus ring outer y",
            );
            approx_eq(
                outer_ring.size[0],
                switch_desc.rect.size.x + outset_x * 2.0,
                1e-3,
                "focus ring outer w",
            );
            approx_eq(
                outer_ring.size[1],
                switch_desc.rect.size.y + outset_y * 2.0,
                1e-3,
                "focus ring outer h",
            );
        }
    }
}

#[test]
fn concentric_radii_enforce_sharp_zero_and_inherit_superellipse_curvature() {
    let mut theme = ThemeState::default();
    assert!(theme.set_outline_settings(OutlineSettings {
        primary_width: 3.0,
        outset_gap: 2.0,
    }));
    let metrics = theme.outline_metrics();
    let expand = metrics.outset_gap + metrics.selection_outline_width; // 5.0px

    let items_desc = ItemsViewDesc::new(Rect::new(16.0, 16.0, 300.0, 110.0), 3)
        .grid(3)
        .selected(1);
    let focused_state = ControlState {
        focused: true,
        focus_visible: true,
        ..ControlState::default()
    };

    // 1. 直角模式组合（CornerPreset::Sharp 与 CornerRadiusScale::None）：外框与焦点环圆角严格归 0.0。
    let sharp_contexts = [
        CornerContext::new(CornerSettings {
            preset: CornerPreset::Sharp,
            radius_scale: CornerRadiusScale::Generous,
            ..CornerSettings::default()
        }),
        CornerContext::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::None,
            ..CornerSettings::default()
        }),
    ];
    for ctx in sharp_contexts {
        assert_eq!(concentric_outset_radius(10.0, expand, ctx), 0.0);

        let mut collector = SceneCollector::new(1);
        collector.set_outline_from_theme(&theme);
        collector.set_corner_context(ctx);
        collector.push(
            100,
            emit_items_view(100, &items_desc, focused_state, &mut []),
        );

        let outline = collector.span(100).expect("items span")[1 + 2 + 1];
        assert_eq!(
            outline.corner_radii, [0; 4],
            "sharp mode must force selection outline corner_radii to 0.0"
        );
        let adorner = collector
            .focus_adorner_span(100)
            .expect("sharp focus adorner");
        assert_eq!(
            adorner[0].corner_radii, [0; 4],
            "sharp mode must force focus ring inner corner_radii to 0.0"
        );
        assert_eq!(
            adorner[1].corner_radii, [0; 4],
            "sharp mode must force focus ring outer corner_radii to 0.0"
        );
    }

    // 2. 圆角模式组合（XiaomiAlive + Standard / XiaomiAlive + Generous / Standard + Generous）：
    //    外框圆角严格等于 `缩放后内层圆角 + 外扩距离`，且继承 CornerContext 超椭圆曲率 n。
    let rounded_contexts = [
        CornerContext::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::Standard,
            ..CornerSettings::default()
        }),
        CornerContext::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::Generous,
            ..CornerSettings::default()
        }),
        CornerContext::new(CornerSettings {
            preset: CornerPreset::CssRound,
            radius_scale: CornerRadiusScale::Generous,
            ..CornerSettings::default()
        }),
    ];
    for ctx in rounded_contexts {
        let mut collector = SceneCollector::new(1);
        collector.set_outline_from_theme(&theme);
        collector.set_corner_context(ctx);
        collector.push(
            200,
            emit_items_view(200, &items_desc, focused_state, &mut []),
        );

        let expected_n = ctx.settings.effective_n();
        let scaled_item_r = ctx.apply_to_radii([4.0; 4], false)[0];
        let expected_outline_r = scaled_item_r + expand;

        let outline = collector.span(200).expect("items span")[1 + 2 + 1];
        for corner_r in outline.corner_radii {
            approx_eq(
                f16_to_f32(corner_r),
                expected_outline_r,
                0.08,
                "concentric selection outline radius",
            );
        }
        approx_eq(
            outline.corner_n(),
            expected_n,
            0.05,
            "selection outline inherits superellipse n",
        );

        let (_, focus_outset_y) = FocusVisualMargin::Standard.outset_with_metrics(metrics);
        let expected_focus_outer_r = ctx.apply_to_radii([8.0; 4], false)[0] + focus_outset_y;
        let expected_focus_inner_r =
            (expected_focus_outer_r - metrics.focus_ring_outer_width).max(0.0);
        let adorner = collector.focus_adorner_span(200).expect("focus adorner");
        approx_eq(
            f16_to_f32(adorner[1].corner_radii[0]),
            expected_focus_outer_r,
            0.1,
            "focus ring outer concentric radius",
        );
        approx_eq(
            f16_to_f32(adorner[0].corner_radii[0]),
            expected_focus_inner_r,
            0.1,
            "focus ring inner concentric radius",
        );
        approx_eq(
            adorner[0].corner_n(),
            expected_n,
            0.05,
            "focus ring inner inherits superellipse n",
        );
        approx_eq(
            adorner[1].corner_n(),
            expected_n,
            0.05,
            "focus ring outer inherits superellipse n",
        );
    }

    // 3. inner_radius == 0.0（含局部混合直角）：即使在 XiaomiAlive + Generous 模式下，零圆角端仍严格归 0.0。
    let generous_xiaomi = CornerContext::new(CornerSettings {
        preset: CornerPreset::XiaomiAlive,
        radius_scale: CornerRadiusScale::Generous,
        ..CornerSettings::default()
    });
    let rect = Rect::new(40.0, 40.0, 120.0, 60.0);
    let zero_outline = outset_outline_from_theme(
        rect,
        0.0,
        Token::PRIMARY,
        OutlineWidthRole::Primary,
        &theme,
        generous_xiaomi,
        0.0,
        1.0,
        10,
    );
    assert_eq!(
        zero_outline.corner_radii, [0; 4],
        "inner_radius == 0.0 must stay strictly 0.0 even under Generous XiaomiAlive"
    );

    let mixed_outline = outset_outline_radii_from_theme(
        rect,
        [8.0, 0.0, 4.0, 0.0],
        Token::PRIMARY,
        OutlineWidthRole::Primary,
        &theme,
        generous_xiaomi,
        0.0,
        1.0,
        10,
    );
    let (expected_mixed, expected_n) =
        resolve_concentric_outset_radii([8.0, 0.0, 4.0, 0.0], expand, generous_xiaomi);
    approx_eq(
        f16_to_f32(mixed_outline.corner_radii[0]),
        expected_mixed[0],
        0.08,
        "mixed corner[0]",
    );
    assert_eq!(mixed_outline.corner_radii[1], 0);
    approx_eq(
        f16_to_f32(mixed_outline.corner_radii[2]),
        expected_mixed[2],
        0.08,
        "mixed corner[2]",
    );
    assert_eq!(mixed_outline.corner_radii[3], 0);
    approx_eq(mixed_outline.corner_n(), expected_n, 0.05, "mixed corner_n");

    let mut zero_focus_collector = SceneCollector::new(1);
    zero_focus_collector.set_outline_from_theme(&theme);
    zero_focus_collector.set_corner_context(generous_xiaomi);
    let zero_focus_out = WidgetOutput {
        focus_visual: Some(FocusVisualSpec::standard(rect, 0.0)),
        ..WidgetOutput::default()
    };
    zero_focus_collector.push(300, zero_focus_out);
    let zero_adorner = zero_focus_collector
        .focus_adorner_span(300)
        .expect("zero-radius focus adorner");
    assert_eq!(zero_adorner[0].corner_radii, [0; 4]);
    assert_eq!(zero_adorner[1].corner_radii, [0; 4]);
}

#[test]
fn dual_track_semantics_and_focus_visual_policy_stay_strictly_isolated() {
    let router = Router::default();
    let items_desc = ItemsViewDesc::new(Rect::new(12.0, 12.0, 300.0, 120.0), 4)
        .grid(2)
        .selected(1);
    let card_rect = Rect::new(12.0, 160.0, 260.0, 72.0);
    let card_desc = FeatureCardDesc::new("Card", "Details", FluentIcon::Sparkles)
        .with_rect(card_rect)
        .selected(true);

    // 1. FocusVisualPolicy::Auto vs Always vs Never：仅控制 FocusRing，绝不隐藏选中外框。
    let policy_cases = [
        (FocusVisualPolicy::Auto, false, false),
        (FocusVisualPolicy::Auto, true, true),
        (FocusVisualPolicy::Always, false, true),
        (FocusVisualPolicy::Always, true, true),
        (FocusVisualPolicy::Never, true, false),
    ];

    let mut theme = ThemeState::default();
    assert!(theme.set_outline_settings(OutlineSettings {
        primary_width: 2.0,
        outset_gap: 1.0,
    }));

    for (policy, keyboard_focus_visible, expect_focus_ring) in policy_cases {
        let ctrl = ControlState::resolve_with_focus_policy(
            50,
            &router,
            Some(50),
            keyboard_focus_visible,
            policy,
            false,
            true,
        );
        assert!(
            ctrl.selected,
            "selected state must never be cleared by policy"
        );
        assert_eq!(
            ctrl.focus_visible, expect_focus_ring,
            "policy={policy:?}, keyboard_focus_visible={keyboard_focus_visible}"
        );

        let mut collector = SceneCollector::new(1);
        collector.set_outline_from_theme(&theme);
        collector.set_focus_visual_policy(policy);
        collector.push(50, emit_items_view(50, &items_desc, ctrl, &mut []));

        // 选中外框在所有策略下均保持可见且为 Token::PRIMARY。
        let outline = collector.span(50).expect("items span")[1 + 2 + 1];
        assert_eq!(outline.prim_type(), PrimType::Stroke);
        assert_eq!(outline.border_token_or_tex, u32::from(Token::PRIMARY.raw()));
        approx_eq(
            outline.opacity(),
            1.0,
            0.01,
            "selection outline must remain visible regardless of FocusVisualPolicy",
        );

        // 焦点环严格受策略控制。
        assert_eq!(
            collector.focus_adorner_span(50).is_some(),
            expect_focus_ring,
            "focus ring presence mismatch for policy={policy:?}, kb={keyboard_focus_visible}"
        );
    }

    // 2. 跨主宽度（1.0 / 2.0 / 4.0px）验证 1.0x 选中外框、0.75x 轻焦点与双层焦点环缩放比例精确一致。
    for primary_w in [1.0_f32, 2.0, 4.0] {
        let mut t = ThemeState::default();
        let _ = t.set_outline_settings(OutlineSettings {
            primary_width: primary_w,
            outset_gap: 0.0,
        });
        let mut collector = SceneCollector::new(1);
        collector.set_outline_from_theme(&t);
        collector.set_focus_visual_policy(FocusVisualPolicy::Always);

        let ctrl = ControlState {
            focused: true,
            focus_visible: true,
            selected: true,
            ..ControlState::default()
        };
        collector.push(60, emit_items_view(60, &items_desc, ctrl, &mut []));
        collector.push(
            61,
            emit_feature_card(61, &card_desc, ControlState::default(), &[], &[]),
        );

        let selection_outline = collector.span(60).expect("items span")[1 + 2 + 1];
        let light_focus_outline = collector
            .span(61)
            .expect("feature card span")
            .iter()
            .copied()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("feature card light focus outline");
        let focus_adorner = collector.focus_adorner_span(60).expect("focus adorner");

        // 1.0x 选中外框
        approx_eq(
            f16_to_f32(selection_outline.border_width),
            primary_w,
            0.02,
            "1.0x selection outline width",
        );
        // 0.75x 轻焦点外框
        approx_eq(
            f16_to_f32(light_focus_outline.border_width),
            primary_w * 0.75,
            0.02,
            "0.75x light focus outline width",
        );
        // 双层焦点环：外层 2.0 * (primary_w / 2.0) = primary_w，内层 1.0 * (primary_w / 2.0) = primary_w * 0.5
        approx_eq(
            f16_to_f32(focus_adorner[1].border_width),
            primary_w,
            0.02,
            "focus ring outer width",
        );
        approx_eq(
            f16_to_f32(focus_adorner[0].border_width),
            primary_w * 0.5,
            0.02,
            "focus ring inner width",
        );
        assert_eq!(
            focus_adorner[0].border_token_or_tex as u16,
            Token::FOCUS_RING_INNER.raw()
        );
        assert_eq!(
            focus_adorner[1].border_token_or_tex as u16,
            Token::FOCUS_RING.raw()
        );
        assert_ne!(
            selection_outline.border_token_or_tex as u16,
            focus_adorner[1].border_token_or_tex as u16
        );
    }
}

#[test]
fn changing_outline_width_and_gap_preserves_zero_layout_reflow() {
    let items_desc = ItemsViewDesc::new(Rect::new(20.0, 24.0, 340.0, 128.0), 6)
        .grid(3)
        .selected(2);
    let switch_desc = SwitchDesc::new(Rect::new(20.0, 180.0, 92.0, 28.0), "Enable");
    let card_desc = FeatureCardDesc::new("Feature", "Summary", FluentIcon::Sparkles)
        .with_rect(Rect::new(20.0, 230.0, 260.0, 72.0))
        .selected(true);
    let focused = ControlState {
        focused: true,
        focus_visible: true,
        ..ControlState::default()
    };

    let configs = [
        OutlineSettings {
            primary_width: 1.0,
            outset_gap: 0.0,
        },
        OutlineSettings {
            primary_width: 2.0,
            outset_gap: 0.0,
        },
        OutlineSettings {
            primary_width: 2.0,
            outset_gap: 2.0,
        },
        OutlineSettings {
            primary_width: 4.0,
            outset_gap: 4.0,
        },
    ];

    let mut baseline_item_body: Option<([f32; 2], [f32; 2], u16)> = None;
    let mut baseline_switch_body: Option<Vec<([f32; 2], [f32; 2])>> = None;
    let mut baseline_card_body: Option<([f32; 2], [f32; 2])> = None;

    for settings in configs {
        let mut theme = ThemeState::default();
        let _ = theme.set_outline_settings(settings);

        let mut collector = SceneCollector::new(1);
        collector.set_outline_from_theme(&theme);
        collector.push(1, emit_items_view(1, &items_desc, focused, &mut []));
        let switch_out = emit_switch(2, &switch_desc, focused, &[], SwitchTokens::standard());
        assert_eq!(
            switch_out.hit.as_ref().map(|h| h.bounds),
            Some(switch_desc.rect),
            "switch hit bounds must stay invariant"
        );
        collector.push(2, switch_out);
        collector.push(
            3,
            emit_feature_card(3, &card_desc, ControlState::default(), &[], &[]),
        );

        let selected_card = collector.span(1).expect("items span")[1 + 2 * 2];
        let item_geom = (
            selected_card.local_pos,
            selected_card.size,
            selected_card.border_width,
        );
        assert_eq!(
            selected_card.border_width,
            f32_to_f16(1.0),
            "card static border must stay 1.0px"
        );
        if let Some(base) = baseline_item_body {
            assert_eq!(
                item_geom, base,
                "ItemsView selected card layout rect shifted under {settings:?}"
            );
        } else {
            baseline_item_body = Some(item_geom);
        }

        let switch_geom: Vec<([f32; 2], [f32; 2])> = collector
            .span(2)
            .expect("switch span")
            .iter()
            .map(|p| (p.local_pos, p.size))
            .collect();
        if let Some(ref base) = baseline_switch_body {
            assert_eq!(
                &switch_geom, base,
                "Switch body layout rects shifted under {settings:?}"
            );
        } else {
            baseline_switch_body = Some(switch_geom);
        }

        let card_body = collector.span(3).expect("feature card span")[0];
        let card_geom = (card_body.local_pos, card_body.size);
        if let Some(base) = baseline_card_body {
            assert_eq!(
                card_geom, base,
                "FeatureCard body layout rect shifted under {settings:?}"
            );
        } else {
            baseline_card_body = Some(card_geom);
        }

        // 同时验证动态安全留白随宽度与间距单调递增。
        let metrics = theme.outline_metrics();
        approx_eq(
            metrics.safe_margin(1.0),
            (metrics.selection_outline_width + metrics.outset_gap).max(1.0),
            1e-4,
            "safe_margin tracks width + gap",
        );
    }
}
