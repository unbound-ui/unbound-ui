pub mod model;
pub mod view;

pub use model::{
    SLIDER_BLUR_RADIUS_MAX, SLIDER_BLUR_RADIUS_MIN, SLIDER_BORDER_OPACITY_MAX,
    SLIDER_BORDER_OPACITY_MIN, SLIDER_BORDER_WIDTH_MAX, SLIDER_BORDER_WIDTH_MIN,
    SLIDER_CTRL_HEIGHT_MAX, SLIDER_CTRL_HEIGHT_MIN, SLIDER_LUMINOSITY_OPACITY_MAX,
    SLIDER_LUMINOSITY_OPACITY_MIN, SLIDER_NOISE_OPACITY_MAX, SLIDER_NOISE_OPACITY_MIN,
    SLIDER_PANEL_ALPHA_DELTA_MIN, SLIDER_SATURATION_MAX, SLIDER_SATURATION_MIN,
    SLIDER_SHADOW_SCALE_MAX, SLIDER_SHADOW_SCALE_MIN, SLIDER_SPACING_MAX, SLIDER_SPACING_MIN,
    SLIDER_SURFACE_OPACITY_MAX, SLIDER_SURFACE_OPACITY_MIN, ThemeEditorAction,
    ThemeEditorController, ThemeEditorNotice, ThemeEditorNoticeTone, ThemeEditorSection,
    host_theme_label, panel_alpha_delta_max_for_opacity, preset_label, spacing_preset_label,
    surface_style_label, tab_active_style_label,
};
pub use view::{ThemeEditorApp, ThemeEditorHeaderBarWidget, create_theme_editor_app_factory};

#[cfg(test)]
mod tests {
    use unbound_app::theme_editor_window::{ThemeEditorBridge, ThemeEditorHostEnv};
    use unbound_app::{AppEvent, AppRuntime, PointerButton};
    use unbound_math::Vec2;
    use unbound_theme::{
        DEFAULT_SLIDER_COALESCE_WINDOW_MS, DIAG_L0_CLAMPED, FLOATING_MAX_SPACING,
        FloatingSpacingPreset, FloatingTintPreset, SurfaceStyle, TabActiveStyle, ThemeFile,
        ThemeKind, ThemeMeta,
    };

    use super::*;

    fn test_bridge() -> ThemeEditorBridge {
        ThemeEditorBridge::new(
            ThemeFile::new(ThemeMeta::default()),
            ThemeEditorHostEnv {
                host_theme: ThemeKind::Dark,
                host_title: "测试窗口".to_owned(),
                ..ThemeEditorHostEnv::default()
            },
        )
    }

    #[test]
    fn five_sections_cover_all_required_categories() {
        assert_eq!(ThemeEditorSection::ALL.len(), 5);
        assert_eq!(
            ThemeEditorSection::ALL,
            [
                ThemeEditorSection::SurfaceAndOpacity,
                ThemeEditorSection::BorderAndShadow,
                ThemeEditorSection::CornerAndMetrics,
                ThemeEditorSection::TabActiveStyle,
                ThemeEditorSection::ImportExportShare,
            ]
        );
    }

    #[test]
    fn controller_supports_presets_undo_redo_reset_discard_apply_and_sync() {
        let bridge = test_bridge();
        let mut controller = ThemeEditorController::new(bridge.clone());

        assert!(!controller.has_uncommitted_changes());
        assert!(!controller.can_undo());
        assert!(!controller.can_redo());

        assert!(controller.handle_action(ThemeEditorAction::SelectPreset(
            FloatingTintPreset::DeepClear
        )));
        assert!(controller.has_uncommitted_changes());
        assert!(controller.can_undo());
        assert!(bridge.take_host_update().is_some());

        assert!(
            controller.handle_action(ThemeEditorAction::SetSurfaceStyle(SurfaceStyle::Acrylic))
        );
        assert!(
            controller.handle_action(ThemeEditorAction::SetSpacingPreset(
                FloatingSpacingPreset::Compact
            ))
        );
        assert!(
            controller.handle_action(ThemeEditorAction::SetTabActiveStyle(
                TabActiveStyle::TranslucentAccentBorder
            ))
        );
        assert!(
            controller.handle_action(ThemeEditorAction::SetTabActiveStyle(
                TabActiveStyle::SolidAccent
            ))
        );
        assert!(
            controller.handle_action(ThemeEditorAction::SetTabActiveStyle(
                TabActiveStyle::AdaptiveMonochrome
            ))
        );

        assert!(controller.handle_action(ThemeEditorAction::Undo));
        assert!(controller.can_redo());
        assert!(controller.handle_action(ThemeEditorAction::Redo));

        assert!(controller.handle_action(ThemeEditorAction::ResetToSafeDefault));
        assert!(controller.can_undo());
        assert!(controller.handle_action(ThemeEditorAction::Undo));

        assert!(controller.handle_action(ThemeEditorAction::Apply));
        assert!(!controller.has_uncommitted_changes());
        let committed_update = bridge.take_host_update().expect("committed update");
        assert!(committed_update.committed_file.is_some());

        assert!(controller.handle_action(ThemeEditorAction::SetBorderWidth(2.0)));
        assert!(controller.has_uncommitted_changes());
        assert!(controller.handle_action(ThemeEditorAction::Discard));
        assert!(!controller.has_uncommitted_changes());
    }

    #[test]
    fn controller_intercepts_unsaved_close_and_supports_save_or_discard_close() {
        let bridge = test_bridge();
        let mut controller = ThemeEditorController::new(bridge.clone());

        assert!(!controller.close_confirm_open());
        let _ = controller.handle_action(ThemeEditorAction::RequestClose);
        assert!(!controller.close_confirm_open());

        assert!(controller.handle_action(ThemeEditorAction::SetSurfaceOpacity(0.82)));
        let _ = controller.handle_action(ThemeEditorAction::RequestClose);
        assert!(controller.close_confirm_open());

        let _ = controller.handle_action(ThemeEditorAction::CancelClose);
        assert!(!controller.close_confirm_open());

        let _ = controller.handle_action(ThemeEditorAction::RequestClose);
        assert!(controller.close_confirm_open());
        let _ = controller.handle_action(ThemeEditorAction::ConfirmDiscardAndClose);
        assert!(!controller.close_confirm_open());
        assert!(!controller.has_uncommitted_changes());

        assert!(controller.handle_action(ThemeEditorAction::SetShadowScale(1.4)));
        let _ = controller.handle_action(ThemeEditorAction::RequestClose);
        assert!(controller.close_confirm_open());
        let _ = controller.handle_action(ThemeEditorAction::ConfirmApplyAndClose);
        assert!(!controller.close_confirm_open());
        assert!(!controller.has_uncommitted_changes());
        assert!(
            bridge
                .take_host_update()
                .and_then(|u| u.committed_file)
                .is_some()
        );
    }

    #[test]
    fn controller_exports_imports_and_applies_safe_fixes_on_low_opacity_warnings() {
        let bridge = test_bridge();
        let mut controller = ThemeEditorController::new(bridge);

        assert!(controller.handle_action(ThemeEditorAction::ExportJson));
        let exported = controller.json_buffer().to_owned();
        assert!(!exported.trim().is_empty());

        assert!(controller.handle_action(ThemeEditorAction::SetSurfaceOpacity(0.1)));
        assert!(controller.import_json(&exported));
        assert!(!controller.import_json("{not-valid-json"));

        assert!(controller.handle_action(ThemeEditorAction::SetSurfaceOpacity(0.12)));
        assert!(controller.handle_action(ThemeEditorAction::ToggleDiagnosticsDrawer));
        assert!(controller.diagnostics_drawer_open());
        let _ = controller.handle_action(ThemeEditorAction::ApplyAllSafeFixes);
    }

    #[test]
    fn theme_editor_app_renders_in_headless_runtime_with_safe_theme_isolation() {
        let bridge = test_bridge();
        let mut rt = AppRuntime::new(ThemeEditorApp::new(bridge), Vec2::new(460.0, 760.0));
        rt.context_mut().set_theme(ThemeKind::Dark);
        let report = rt.frame(1.0 / 60.0);
        assert!(report.primitives > 0);
        assert!(rt.context().custom_palettes().is_none());
    }

    fn assert_no_l0_clamp_diagnostics(controller: &ThemeEditorController, label: &str) {
        let l0_items: Vec<_> = controller
            .diagnostics()
            .items
            .iter()
            .filter(|d| d.code == DIAG_L0_CLAMPED)
            .collect();
        assert!(
            l0_items.is_empty(),
            "slider endpoint `{label}` should not trigger L0 clamp diagnostics, got: {l0_items:?}"
        );
    }

    #[test]
    fn all_fourteen_slider_endpoints_align_with_l0_without_clamp_diagnostics() {
        let eps = 1e-4_f32;
        let check_case = |label: &str, action: ThemeEditorAction| {
            let mut controller = ThemeEditorController::new(test_bridge());
            let _ = controller.handle_action_at(action, 100);
            assert_no_l0_clamp_diagnostics(&controller, label);
            controller
        };

        let c = check_case(
            "surface_opacity.min",
            ThemeEditorAction::SetSurfaceOpacity(SLIDER_SURFACE_OPACITY_MIN),
        );
        assert!((c.clamped_recipe().surface_opacity - SLIDER_SURFACE_OPACITY_MIN).abs() < eps);
        let c = check_case(
            "surface_opacity.max",
            ThemeEditorAction::SetSurfaceOpacity(SLIDER_SURFACE_OPACITY_MAX),
        );
        assert!((c.clamped_recipe().surface_opacity - SLIDER_SURFACE_OPACITY_MAX).abs() < eps);

        let c = check_case(
            "blur_radius.min",
            ThemeEditorAction::SetBlurRadius(SLIDER_BLUR_RADIUS_MIN),
        );
        assert!((c.clamped_recipe().blur_radius - SLIDER_BLUR_RADIUS_MIN).abs() < eps);
        let c = check_case(
            "blur_radius.max",
            ThemeEditorAction::SetBlurRadius(SLIDER_BLUR_RADIUS_MAX),
        );
        assert!((c.clamped_recipe().blur_radius - SLIDER_BLUR_RADIUS_MAX).abs() < eps);

        let c = check_case(
            "saturation.min",
            ThemeEditorAction::SetSaturation(SLIDER_SATURATION_MIN),
        );
        assert!((c.clamped_recipe().saturation - SLIDER_SATURATION_MIN).abs() < eps);
        let c = check_case(
            "saturation.max",
            ThemeEditorAction::SetSaturation(SLIDER_SATURATION_MAX),
        );
        assert!((c.clamped_recipe().saturation - SLIDER_SATURATION_MAX).abs() < eps);

        let mut delta_ctrl = ThemeEditorController::new(test_bridge());
        let max_delta = delta_ctrl.panel_alpha_delta_max();
        let _ = delta_ctrl.handle_action_at(
            ThemeEditorAction::SetPanelAlphaDelta(SLIDER_PANEL_ALPHA_DELTA_MIN),
            100,
        );
        assert_no_l0_clamp_diagnostics(&delta_ctrl, "panel_alpha_delta.min");
        assert!(
            (delta_ctrl.clamped_recipe().panel_alpha_delta - SLIDER_PANEL_ALPHA_DELTA_MIN).abs()
                < eps
        );
        let _ = delta_ctrl.handle_action_at(ThemeEditorAction::SetPanelAlphaDelta(max_delta), 500);
        assert_no_l0_clamp_diagnostics(&delta_ctrl, "panel_alpha_delta.max");
        assert!((delta_ctrl.clamped_recipe().panel_alpha_delta - max_delta).abs() < eps);

        let c = check_case(
            "luminosity_opacity.min",
            ThemeEditorAction::SetLuminosityOpacity(SLIDER_LUMINOSITY_OPACITY_MIN),
        );
        assert!(
            (c.clamped_recipe().luminosity_opacity - SLIDER_LUMINOSITY_OPACITY_MIN).abs() < eps
        );
        let c = check_case(
            "luminosity_opacity.max",
            ThemeEditorAction::SetLuminosityOpacity(SLIDER_LUMINOSITY_OPACITY_MAX),
        );
        assert!(
            (c.clamped_recipe().luminosity_opacity - SLIDER_LUMINOSITY_OPACITY_MAX).abs() < eps
        );

        let c = check_case(
            "noise_opacity.min",
            ThemeEditorAction::SetNoiseOpacity(SLIDER_NOISE_OPACITY_MIN),
        );
        assert!((c.clamped_recipe().noise_opacity - SLIDER_NOISE_OPACITY_MIN).abs() < eps);
        let c = check_case(
            "noise_opacity.max",
            ThemeEditorAction::SetNoiseOpacity(SLIDER_NOISE_OPACITY_MAX),
        );
        assert!((c.clamped_recipe().noise_opacity - SLIDER_NOISE_OPACITY_MAX).abs() < eps);

        let c = check_case(
            "border_opacity.min",
            ThemeEditorAction::SetBorderOpacity(SLIDER_BORDER_OPACITY_MIN),
        );
        assert!((c.clamped_recipe().border_opacity - SLIDER_BORDER_OPACITY_MIN).abs() < eps);
        let c = check_case(
            "border_opacity.max",
            ThemeEditorAction::SetBorderOpacity(SLIDER_BORDER_OPACITY_MAX),
        );
        assert!((c.clamped_recipe().border_opacity - SLIDER_BORDER_OPACITY_MAX).abs() < eps);

        let c = check_case(
            "border_width.min",
            ThemeEditorAction::SetBorderWidth(SLIDER_BORDER_WIDTH_MIN),
        );
        assert!((c.clamped_recipe().border_width - SLIDER_BORDER_WIDTH_MIN).abs() < eps);
        let c = check_case(
            "border_width.max",
            ThemeEditorAction::SetBorderWidth(SLIDER_BORDER_WIDTH_MAX),
        );
        assert!((c.clamped_recipe().border_width - SLIDER_BORDER_WIDTH_MAX).abs() < eps);

        let c = check_case(
            "shadow_scale.min",
            ThemeEditorAction::SetShadowScale(SLIDER_SHADOW_SCALE_MIN),
        );
        assert!((c.clamped_recipe().shadow_scale - SLIDER_SHADOW_SCALE_MIN).abs() < eps);
        let c = check_case(
            "shadow_scale.max",
            ThemeEditorAction::SetShadowScale(SLIDER_SHADOW_SCALE_MAX),
        );
        assert!((c.clamped_recipe().shadow_scale - SLIDER_SHADOW_SCALE_MAX).abs() < eps);

        let c = check_case(
            "edge_inset.min",
            ThemeEditorAction::SetEdgeInset(SLIDER_SPACING_MIN),
        );
        assert!((c.resolved_metrics().edge_inset - SLIDER_SPACING_MIN).abs() < eps);
        let c = check_case(
            "edge_inset.max",
            ThemeEditorAction::SetEdgeInset(SLIDER_SPACING_MAX),
        );
        assert!((c.resolved_metrics().edge_inset - SLIDER_SPACING_MAX).abs() < eps);

        let c = check_case(
            "bar_pad.min",
            ThemeEditorAction::SetBarPad(SLIDER_SPACING_MIN),
        );
        assert!((c.resolved_metrics().bar_pad - SLIDER_SPACING_MIN).abs() < eps);
        let c = check_case(
            "bar_pad.max",
            ThemeEditorAction::SetBarPad(SLIDER_SPACING_MAX),
        );
        assert!((c.resolved_metrics().bar_pad - SLIDER_SPACING_MAX).abs() < eps);

        let c = check_case(
            "ctrl_h.min",
            ThemeEditorAction::SetCtrlHeight(SLIDER_CTRL_HEIGHT_MIN),
        );
        assert!((c.resolved_metrics().ctrl_h - SLIDER_CTRL_HEIGHT_MIN).abs() < eps);
        let c = check_case(
            "ctrl_h.max",
            ThemeEditorAction::SetCtrlHeight(SLIDER_CTRL_HEIGHT_MAX),
        );
        assert!((c.resolved_metrics().ctrl_h - SLIDER_CTRL_HEIGHT_MAX).abs() < eps);

        let c = check_case(
            "panel_pad.min",
            ThemeEditorAction::SetPanelPad(SLIDER_SPACING_MIN),
        );
        assert!((c.resolved_metrics().panel_pad - SLIDER_SPACING_MIN).abs() < eps);
        let c = check_case(
            "panel_pad.max",
            ThemeEditorAction::SetPanelPad(SLIDER_SPACING_MAX),
        );
        assert!((c.resolved_metrics().panel_pad - SLIDER_SPACING_MAX).abs() < eps);

        let c = check_case(
            "section_gap.min",
            ThemeEditorAction::SetSectionGap(SLIDER_SPACING_MIN),
        );
        assert!((c.resolved_metrics().section_gap - SLIDER_SPACING_MIN).abs() < eps);
        let c = check_case(
            "section_gap.max",
            ThemeEditorAction::SetSectionGap(SLIDER_SPACING_MAX),
        );
        assert!((c.resolved_metrics().section_gap - SLIDER_SPACING_MAX).abs() < eps);
    }

    #[test]
    fn edge_inset_slider_preserves_airy_and_spacious_presets_without_truncation() {
        const { assert!(SLIDER_SPACING_MAX >= 54.0) };
        assert_eq!(SLIDER_SPACING_MAX, FLOATING_MAX_SPACING);

        let mut controller = ThemeEditorController::new(test_bridge());
        assert!(controller.handle_action_at(
            ThemeEditorAction::SetSpacingPreset(FloatingSpacingPreset::Airy),
            100,
        ));
        assert!((controller.resolved_metrics().edge_inset - 42.0).abs() < 1e-4);

        assert!(controller.handle_action_at(
            ThemeEditorAction::SetSpacingPreset(FloatingSpacingPreset::Spacious),
            200,
        ));
        assert!((controller.resolved_metrics().edge_inset - 54.0).abs() < 1e-4);

        assert!(controller.handle_action_at(ThemeEditorAction::SetEdgeInset(42.0), 300));
        assert!((controller.resolved_metrics().edge_inset - 42.0).abs() < 1e-4);
        assert!(controller.handle_action_at(ThemeEditorAction::SetEdgeInset(54.0), 400));
        assert!((controller.resolved_metrics().edge_inset - 54.0).abs() < 1e-4);
        assert_no_l0_clamp_diagnostics(&controller, "edge_inset.spacious");
    }

    #[test]
    fn hundred_slider_drags_within_300ms_coalesce_into_single_undo_entry() {
        let mut controller = ThemeEditorController::new(test_bridge());
        let initial_blur = controller.clamped_recipe().blur_radius;

        for i in 0..100_u64 {
            let value = SLIDER_BLUR_RADIUS_MIN
                + (SLIDER_BLUR_RADIUS_MAX - SLIDER_BLUR_RADIUS_MIN) * ((i + 1) as f32 / 100.0);
            let now_ms = 1_000 + i * 2;
            assert!(controller.handle_action_at(ThemeEditorAction::SetBlurRadius(value), now_ms));
        }

        assert!(controller.has_active_continuous_edit());
        assert_eq!(controller.undo_len(), 1);
        assert!((controller.clamped_recipe().blur_radius - SLIDER_BLUR_RADIUS_MAX).abs() < 1e-4);

        assert!(controller.commit_continuous_edit());
        assert!(!controller.has_active_continuous_edit());
        assert_eq!(controller.undo_len(), 1);

        assert!(controller.handle_action_at(ThemeEditorAction::SetBlurRadius(12.0), 1_210));
        assert_eq!(controller.undo_len(), 2);

        assert!(controller.handle_action_at(
            ThemeEditorAction::SetBlurRadius(20.0),
            1_210 + DEFAULT_SLIDER_COALESCE_WINDOW_MS,
        ));
        assert_eq!(controller.undo_len(), 3);

        assert!(controller.handle_action_at(
            ThemeEditorAction::SetSurfaceStyle(SurfaceStyle::Translucent),
            1_600,
        ));
        assert!(!controller.has_active_continuous_edit());
        assert_eq!(controller.undo_len(), 4);

        for _ in 0..4 {
            assert!(controller.handle_action_at(ThemeEditorAction::Undo, 2_000));
        }
        assert_eq!(controller.undo_len(), 0);
        assert!((controller.clamped_recipe().blur_radius - initial_blur).abs() < 1e-4);
    }

    #[test]
    fn all_fourteen_sliders_coalesce_continuous_drags() {
        let mut controller = ThemeEditorController::new(test_bridge());
        let cases: Vec<(&str, ThemeEditorAction, ThemeEditorAction)> = vec![
            (
                "surface_opacity",
                ThemeEditorAction::SetSurfaceOpacity(0.50),
                ThemeEditorAction::SetSurfaceOpacity(0.60),
            ),
            (
                "blur_radius",
                ThemeEditorAction::SetBlurRadius(16.0),
                ThemeEditorAction::SetBlurRadius(28.0),
            ),
            (
                "saturation",
                ThemeEditorAction::SetSaturation(1.10),
                ThemeEditorAction::SetSaturation(1.40),
            ),
            (
                "panel_alpha_delta",
                ThemeEditorAction::SetPanelAlphaDelta(0.05),
                ThemeEditorAction::SetPanelAlphaDelta(0.10),
            ),
            (
                "luminosity_opacity",
                ThemeEditorAction::SetLuminosityOpacity(0.20),
                ThemeEditorAction::SetLuminosityOpacity(0.45),
            ),
            (
                "noise_opacity",
                ThemeEditorAction::SetNoiseOpacity(0.02),
                ThemeEditorAction::SetNoiseOpacity(0.05),
            ),
            (
                "border_opacity",
                ThemeEditorAction::SetBorderOpacity(0.15),
                ThemeEditorAction::SetBorderOpacity(0.25),
            ),
            (
                "border_width",
                ThemeEditorAction::SetBorderWidth(0.5),
                ThemeEditorAction::SetBorderWidth(1.5),
            ),
            (
                "shadow_scale",
                ThemeEditorAction::SetShadowScale(0.6),
                ThemeEditorAction::SetShadowScale(1.2),
            ),
            (
                "edge_inset",
                ThemeEditorAction::SetEdgeInset(36.0),
                ThemeEditorAction::SetEdgeInset(54.0),
            ),
            (
                "bar_pad",
                ThemeEditorAction::SetBarPad(8.0),
                ThemeEditorAction::SetBarPad(14.0),
            ),
            (
                "ctrl_h",
                ThemeEditorAction::SetCtrlHeight(34.0),
                ThemeEditorAction::SetCtrlHeight(44.0),
            ),
            (
                "panel_pad",
                ThemeEditorAction::SetPanelPad(16.0),
                ThemeEditorAction::SetPanelPad(24.0),
            ),
            (
                "section_gap",
                ThemeEditorAction::SetSectionGap(12.0),
                ThemeEditorAction::SetSectionGap(20.0),
            ),
        ];

        assert_eq!(cases.len(), 14);
        let mut expected_undo = 0;
        let mut now_ms = 100_u64;
        for (name, first, second) in cases {
            assert!(controller.handle_action_at(first, now_ms), "{name} first");
            assert!(
                controller.handle_action_at(second, now_ms + 50),
                "{name} second"
            );
            expected_undo += 1;
            assert_eq!(
                controller.undo_len(),
                expected_undo,
                "{name} should coalesce two drags within 300ms into 1 undo entry"
            );
            now_ms += 100;
        }
    }

    #[test]
    fn theme_editor_app_commits_continuous_edit_on_pointer_up() {
        let bridge = test_bridge();
        let mut rt = AppRuntime::new(ThemeEditorApp::new(bridge), Vec2::new(460.0, 760.0));
        rt.context_mut().set_theme(ThemeKind::Dark);
        let _ = rt.frame(1.0 / 60.0);

        assert!(
            rt.application_mut()
                .controller_mut()
                .handle_action_at(ThemeEditorAction::SetEdgeInset(54.0), 100)
        );
        assert!(rt.app().controller().has_active_continuous_edit());

        let _ = rt.dispatch(AppEvent::PointerUp {
            pos: Vec2::new(100.0, 100.0),
            button: PointerButton::Left,
            target: None,
        });
        assert!(!rt.app().controller().has_active_continuous_edit());
        assert!(rt.context().custom_palettes().is_none());
    }
}
