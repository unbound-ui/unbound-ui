pub mod i18n;
pub mod model;
pub mod view;

pub use i18n::{
    ThemeEditorStrings, accent_preset_label_for_locale, host_theme_label_for_locale,
    palette_slot_label_for_locale, preset_label_for_locale, section_title_for_locale,
    spacing_preset_label_for_locale, surface_style_label_for_locale,
    tab_active_style_label_for_locale,
};
pub use model::{
    AccentColorPreset, ColorParseError, PaletteOverrideSlot, SLIDER_BLUR_RADIUS_MAX,
    SLIDER_BLUR_RADIUS_MIN, SLIDER_BORDER_OPACITY_MAX, SLIDER_BORDER_OPACITY_MIN,
    SLIDER_BORDER_WIDTH_MAX, SLIDER_BORDER_WIDTH_MIN, SLIDER_CTRL_HEIGHT_MAX,
    SLIDER_CTRL_HEIGHT_MIN, SLIDER_DOCK_WIDTH_MAX, SLIDER_DOCK_WIDTH_MIN,
    SLIDER_LUMINOSITY_OPACITY_MAX, SLIDER_LUMINOSITY_OPACITY_MIN, SLIDER_NOISE_OPACITY_MAX,
    SLIDER_NOISE_OPACITY_MIN, SLIDER_PANEL_ALPHA_DELTA_MIN, SLIDER_PANEL_WIDTH_MAX,
    SLIDER_PANEL_WIDTH_MIN, SLIDER_SATURATION_MAX, SLIDER_SATURATION_MIN, SLIDER_SEG_HEIGHT_MAX,
    SLIDER_SEG_HEIGHT_MIN, SLIDER_SHADOW_SCALE_MAX, SLIDER_SHADOW_SCALE_MIN, SLIDER_SPACING_MAX,
    SLIDER_SPACING_MIN, SLIDER_SURFACE_OPACITY_MAX, SLIDER_SURFACE_OPACITY_MIN, ThemeEditorAction,
    ThemeEditorController, ThemeEditorNotice, ThemeEditorNoticeTone, ThemeEditorSection,
    format_srgb_hex, host_theme_label, linear_color_to_srgb, panel_alpha_delta_max_for_opacity,
    parse_hex_srgb, preset_label, spacing_preset_label, surface_style_label,
    tab_active_style_label, validate_srgb_rgba,
};
pub use view::{ThemeEditorApp, ThemeEditorHeaderBarWidget, create_theme_editor_app_factory};

#[cfg(test)]
mod tests {
    use unbound_app::theme_editor_window::{ThemeEditorBridge, ThemeEditorHostEnv};
    use unbound_app::{AppEvent, AppRuntime, PointerButton};
    use unbound_math::Vec2;
    use unbound_theme::{
        DEFAULT_SLIDER_COALESCE_WINDOW_MS, DIAG_L0_CLAMPED, DIAG_L1_TEXT_CONTRAST,
        FLOATING_MAX_SPACING, FloatingSpacingPreset, FloatingTintPreset, SurfaceStyle,
        TabActiveStyle, ThemeFile, ThemeKind, ThemeMeta, ThemeSafeFixAction,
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
    fn six_sections_cover_all_required_categories() {
        assert_eq!(ThemeEditorSection::ALL.len(), 6);
        assert_eq!(
            ThemeEditorSection::ALL,
            [
                ThemeEditorSection::SurfaceAndOpacity,
                ThemeEditorSection::BorderAndShadow,
                ThemeEditorSection::CornerAndMetrics,
                ThemeEditorSection::TabActiveStyle,
                ThemeEditorSection::AccentAndPalette,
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

        let c = check_case(
            "panel_w.min",
            ThemeEditorAction::SetPanelWidth(SLIDER_PANEL_WIDTH_MIN),
        );
        assert!((c.resolved_metrics().panel_w - SLIDER_PANEL_WIDTH_MIN).abs() < eps);
        let c = check_case(
            "panel_w.max",
            ThemeEditorAction::SetPanelWidth(SLIDER_PANEL_WIDTH_MAX),
        );
        assert!((c.resolved_metrics().panel_w - SLIDER_PANEL_WIDTH_MAX).abs() < eps);

        let c = check_case(
            "dock_w.min",
            ThemeEditorAction::SetDockWidth(SLIDER_DOCK_WIDTH_MIN),
        );
        assert!((c.resolved_metrics().dock_w - SLIDER_DOCK_WIDTH_MIN).abs() < eps);
        let c = check_case(
            "dock_w.max",
            ThemeEditorAction::SetDockWidth(SLIDER_DOCK_WIDTH_MAX),
        );
        assert!((c.resolved_metrics().dock_w - SLIDER_DOCK_WIDTH_MAX).abs() < eps);

        let c = check_case(
            "seg_h.min",
            ThemeEditorAction::SetSegHeight(SLIDER_SEG_HEIGHT_MIN),
        );
        assert!((c.resolved_metrics().seg_h - SLIDER_SEG_HEIGHT_MIN).abs() < eps);
        let c = check_case(
            "seg_h.max",
            ThemeEditorAction::SetSegHeight(SLIDER_SEG_HEIGHT_MAX),
        );
        assert!((c.resolved_metrics().seg_h - SLIDER_SEG_HEIGHT_MAX).abs() < eps);

        let c = check_case(
            "btn_gap.min",
            ThemeEditorAction::SetBtnGap(SLIDER_SPACING_MIN),
        );
        assert!((c.resolved_metrics().btn_gap - SLIDER_SPACING_MIN).abs() < eps);
        let c = check_case(
            "btn_gap.max",
            ThemeEditorAction::SetBtnGap(SLIDER_SPACING_MAX),
        );
        assert!((c.resolved_metrics().btn_gap - SLIDER_SPACING_MAX).abs() < eps);

        let c = check_case(
            "cluster_gap.min",
            ThemeEditorAction::SetClusterGap(SLIDER_SPACING_MIN),
        );
        assert!((c.resolved_metrics().cluster_gap - SLIDER_SPACING_MIN).abs() < eps);
        let c = check_case(
            "cluster_gap.max",
            ThemeEditorAction::SetClusterGap(SLIDER_SPACING_MAX),
        );
        assert!((c.resolved_metrics().cluster_gap - SLIDER_SPACING_MAX).abs() < eps);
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
            (
                "panel_w",
                ThemeEditorAction::SetPanelWidth(280.0),
                ThemeEditorAction::SetPanelWidth(360.0),
            ),
            (
                "dock_w",
                ThemeEditorAction::SetDockWidth(260.0),
                ThemeEditorAction::SetDockWidth(340.0),
            ),
            (
                "seg_h",
                ThemeEditorAction::SetSegHeight(26.0),
                ThemeEditorAction::SetSegHeight(36.0),
            ),
            (
                "btn_gap",
                ThemeEditorAction::SetBtnGap(4.0),
                ThemeEditorAction::SetBtnGap(10.0),
            ),
            (
                "cluster_gap",
                ThemeEditorAction::SetClusterGap(6.0),
                ThemeEditorAction::SetClusterGap(14.0),
            ),
        ];

        assert_eq!(cases.len(), 19);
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

    fn contains_cjk(text: &str) -> bool {
        text.chars()
            .any(|ch| ('\u{4E00}'..='\u{9FFF}').contains(&ch))
    }

    struct FailingClipboard;

    impl unbound_platform::ClipboardProvider for FailingClipboard {
        fn read_text(&mut self) -> Result<Option<String>, unbound_platform::ClipboardError> {
            Err(unbound_platform::ClipboardError::Unavailable)
        }

        fn write_text(&mut self, _text: &str) -> Result<(), unbound_platform::ClipboardError> {
            Err(unbound_platform::ClipboardError::Unavailable)
        }

        fn clear(&mut self) -> Result<(), unbound_platform::ClipboardError> {
            Err(unbound_platform::ClipboardError::Unavailable)
        }
    }

    #[test]
    fn i18n_strings_cover_zh_cn_and_en_us_without_cjk_leak_in_en_us() {
        use unbound_i18n::Locale;
        use unbound_theme::{ThemeSafeFix, ThemeSafeFixAction};

        let zh = ThemeEditorStrings::for_locale(Locale::ZhCn);
        let en = ThemeEditorStrings::for_locale(Locale::EnUs);

        let pairs = [
            (zh.window_title, en.window_title),
            (zh.minimize_accessible_name, en.minimize_accessible_name),
            (zh.close_accessible_name, en.close_accessible_name),
            (zh.undo, en.undo),
            (zh.redo, en.redo),
            (zh.keep_host_active_on, en.keep_host_active_on),
            (zh.keep_host_active_off, en.keep_host_active_off),
            (zh.diagnostics_passed, en.diagnostics_passed),
            (zh.diagnostics_empty, en.diagnostics_empty),
            (zh.diagnostics_fix_all, en.diagnostics_fix_all),
            (zh.diagnostics_fix_single, en.diagnostics_fix_single),
            (zh.close_confirm_prompt, en.close_confirm_prompt),
            (zh.close_confirm_save, en.close_confirm_save),
            (zh.close_confirm_discard, en.close_confirm_discard),
            (zh.close_confirm_cancel, en.close_confirm_cancel),
            (zh.slider_surface_opacity, en.slider_surface_opacity),
            (zh.slider_blur_radius, en.slider_blur_radius),
            (zh.slider_saturation, en.slider_saturation),
            (zh.slider_panel_alpha_delta, en.slider_panel_alpha_delta),
            (zh.slider_luminosity_opacity, en.slider_luminosity_opacity),
            (zh.slider_noise_opacity, en.slider_noise_opacity),
            (zh.slider_border_opacity, en.slider_border_opacity),
            (zh.slider_border_width, en.slider_border_width),
            (zh.slider_shadow_scale, en.slider_shadow_scale),
            (zh.slider_edge_inset, en.slider_edge_inset),
            (zh.slider_bar_pad, en.slider_bar_pad),
            (zh.slider_ctrl_height, en.slider_ctrl_height),
            (zh.slider_panel_pad, en.slider_panel_pad),
            (zh.slider_section_gap, en.slider_section_gap),
            (zh.slider_panel_width, en.slider_panel_width),
            (zh.slider_dock_width, en.slider_dock_width),
            (zh.slider_seg_height, en.slider_seg_height),
            (zh.slider_btn_gap, en.slider_btn_gap),
            (zh.slider_cluster_gap, en.slider_cluster_gap),
            (zh.accent_color_label, en.accent_color_label),
            (zh.palette_overrides_heading, en.palette_overrides_heading),
            (zh.hex_color_placeholder, en.hex_color_placeholder),
            (zh.btn_apply_color, en.btn_apply_color),
            (zh.btn_reset_item, en.btn_reset_item),
            (zh.btn_reset_all_palette, en.btn_reset_all_palette),
            (zh.color_status_custom, en.color_status_custom),
            (zh.color_status_default, en.color_status_default),
            (zh.btn_export, en.btn_export),
            (zh.btn_copy_share, en.btn_copy_share),
            (zh.btn_import, en.btn_import),
            (zh.json_input_placeholder, en.json_input_placeholder),
            (zh.btn_reset_default, en.btn_reset_default),
            (zh.unsaved_changes_hint, en.unsaved_changes_hint),
            (zh.btn_discard, en.btn_discard),
            (zh.btn_apply, en.btn_apply),
            (zh.notice_safe_fix_applied, en.notice_safe_fix_applied),
            (
                zh.notice_all_safe_fixes_applied,
                en.notice_all_safe_fixes_applied,
            ),
            (zh.notice_exported, en.notice_exported),
            (zh.notice_share_copied, en.notice_share_copied),
            (zh.notice_share_ready, en.notice_share_ready),
            (zh.notice_reset_default, en.notice_reset_default),
            (zh.notice_discarded, en.notice_discarded),
            (zh.notice_applied, en.notice_applied),
            (zh.notice_imported, en.notice_imported),
            (zh.notice_accent_reset, en.notice_accent_reset),
            (
                zh.notice_palette_overrides_cleared,
                en.notice_palette_overrides_cleared,
            ),
            (zh.notice_color_out_of_range, en.notice_color_out_of_range),
            (
                zh.notice_palette_reserved_none,
                en.notice_palette_reserved_none,
            ),
        ];

        for (zh_text, en_text) in pairs {
            assert!(!zh_text.is_empty());
            assert!(!en_text.is_empty());
            assert_ne!(zh_text, en_text);
            assert!(
                contains_cjk(zh_text),
                "ZhCn copy should contain CJK: {zh_text}"
            );
            assert!(
                !contains_cjk(en_text),
                "EnUs copy must not contain CJK: {en_text}"
            );
        }

        for section in ThemeEditorSection::ALL {
            let z = zh.section_title(section);
            let e = en.section_title(section);
            assert!(contains_cjk(z));
            assert!(!contains_cjk(e));
        }
        for preset in FloatingTintPreset::ALL {
            assert!(contains_cjk(zh.preset_label(preset)));
            assert!(!contains_cjk(en.preset_label(preset)));
        }
        for style in [
            SurfaceStyle::Acrylic,
            SurfaceStyle::Solid,
            SurfaceStyle::Translucent,
            SurfaceStyle::Flat,
        ] {
            assert!(contains_cjk(zh.surface_style_label(style)));
            assert!(!contains_cjk(en.surface_style_label(style)));
        }
        for spacing in [
            FloatingSpacingPreset::UltraCompact,
            FloatingSpacingPreset::Compact,
            FloatingSpacingPreset::Standard,
            FloatingSpacingPreset::Relaxed,
            FloatingSpacingPreset::Airy,
            FloatingSpacingPreset::Spacious,
        ] {
            assert!(contains_cjk(zh.spacing_preset_label(spacing)));
            assert!(!contains_cjk(en.spacing_preset_label(spacing)));
        }
        for tab in [
            TabActiveStyle::AdaptiveMonochrome,
            TabActiveStyle::TranslucentAccentBorder,
            TabActiveStyle::SolidAccent,
        ] {
            assert!(contains_cjk(zh.tab_active_style_label(tab)));
            assert!(!contains_cjk(en.tab_active_style_label(tab)));
        }
        for slot in PaletteOverrideSlot::ALL {
            assert!(contains_cjk(zh.palette_slot_label(slot)));
            assert!(!contains_cjk(en.palette_slot_label(slot)));
        }
        for preset in AccentColorPreset::ALL {
            assert!(contains_cjk(zh.accent_preset_label(preset)));
            assert!(!contains_cjk(en.accent_preset_label(preset)));
        }
        for kind in [ThemeKind::Light, ThemeKind::Dark, ThemeKind::HighContrast] {
            assert!(contains_cjk(zh.host_theme_label(kind)));
            assert!(!contains_cjk(en.host_theme_label(kind)));
        }
        for idx in 0..3 {
            assert!(contains_cjk(zh.preview_tabs[idx]));
            assert!(!contains_cjk(en.preview_tabs[idx]));
        }

        let sample_fix = ThemeSafeFix {
            diagnostic_code: "L1_LOW_OPACITY".to_owned(),
            path: "overlays.surface_opacity".to_owned(),
            summary: "raise surface_opacity".to_owned(),
            action: ThemeSafeFixAction::SetSurfaceOpacity { value: 0.72 },
        };
        assert!(contains_cjk(&zh.safe_fix_summary(&sample_fix)));
        assert!(!contains_cjk(&en.safe_fix_summary(&sample_fix)));
        assert!(!contains_cjk(&en.diagnostics_badge_label(3)));
        assert!(contains_cjk(&zh.diagnostics_badge_label(3)));
        assert!(!contains_cjk(
            &en.notice_preset_switched(FloatingTintPreset::Obsidian)
        ));
        assert!(!contains_cjk(&en.notice_share_clipboard_fallback("err")));
        assert!(!contains_cjk(&en.notice_imported_with_warnings(2)));
        assert!(!contains_cjk(&en.notice_import_invalid_json("bad")));
        assert!(!contains_cjk(&en.notice_import_unsupported_version(9, 1)));
        assert!(contains_cjk(&zh.notice_accent_updated("#0078D4")));
        assert!(!contains_cjk(&en.notice_accent_updated("#0078D4")));
        assert!(contains_cjk(&zh.notice_palette_override_updated(
            PaletteOverrideSlot::TextPrimary,
            "#FFFFFF"
        )));
        assert!(!contains_cjk(&en.notice_palette_override_updated(
            PaletteOverrideSlot::TextPrimary,
            "#FFFFFF"
        )));
        assert!(contains_cjk(&zh.notice_palette_override_updated_token(
            "TEXT_PRIMARY",
            "#FFFFFF"
        )));
        assert!(!contains_cjk(&en.notice_palette_override_updated_token(
            "TEXT_PRIMARY",
            "#FFFFFF"
        )));
        assert!(contains_cjk(
            &zh.notice_palette_override_reset("TEXT_PRIMARY")
        ));
        assert!(!contains_cjk(
            &en.notice_palette_override_reset("TEXT_PRIMARY")
        ));
        assert!(contains_cjk(&zh.notice_invalid_hex_color("xyz")));
        assert!(!contains_cjk(&en.notice_invalid_hex_color("xyz")));
        assert!(contains_cjk(&zh.notice_unknown_palette_token("NOPE")));
        assert!(!contains_cjk(&en.notice_unknown_palette_token("NOPE")));
    }

    #[test]
    fn model_and_view_contain_no_hardcoded_cjk_literals() {
        assert!(
            !contains_cjk(include_str!("model.rs")),
            "model.rs must route all user-facing strings through i18n.rs"
        );
        assert!(
            !contains_cjk(include_str!("view.rs")),
            "view.rs must route all user-facing strings through i18n.rs"
        );
    }

    #[test]
    fn controller_and_app_sync_locale_from_host_bridge() {
        use unbound_i18n::Locale;

        let zh_env = ThemeEditorHostEnv {
            host_theme: ThemeKind::Dark,
            host_title: "Host".to_owned(),
            locale: Locale::ZhCn,
            ..ThemeEditorHostEnv::default()
        };
        let bridge = ThemeEditorBridge::new(ThemeFile::new(ThemeMeta::default()), zh_env.clone());
        let mut rt = AppRuntime::new(ThemeEditorApp::new(bridge.clone()), Vec2::new(460.0, 760.0));
        let _ = rt.frame(1.0 / 60.0);

        assert_eq!(rt.app().controller().locale(), Locale::ZhCn);
        assert_eq!(rt.context().locale(), Locale::ZhCn);
        assert!(
            rt.application_mut()
                .controller_mut()
                .handle_action(ThemeEditorAction::ExportJson)
        );
        assert_eq!(
            rt.app().controller().notice().map(|n| n.message.as_str()),
            Some(ThemeEditorStrings::ZH_CN.notice_exported)
        );

        let mut en_env = zh_env;
        en_env.locale = Locale::EnUs;
        assert!(bridge.sync_host_environment(en_env));
        let _ = rt.dispatch(AppEvent::Tick { dt: 1.0 / 60.0 });
        let _ = rt.frame(1.0 / 60.0);

        assert_eq!(rt.app().controller().locale(), Locale::EnUs);
        assert_eq!(rt.context().locale(), Locale::EnUs);
        assert!(
            rt.application_mut()
                .controller_mut()
                .handle_action(ThemeEditorAction::ExportJson)
        );
        assert_eq!(
            rt.app().controller().notice().map(|n| n.message.as_str()),
            Some(ThemeEditorStrings::EN_US.notice_exported)
        );
    }

    #[test]
    fn copy_share_json_writes_to_headless_clipboard_and_handles_fallback() {
        use unbound_i18n::Locale;

        let env = ThemeEditorHostEnv {
            host_theme: ThemeKind::Dark,
            host_title: "Host".to_owned(),
            locale: Locale::EnUs,
            ..ThemeEditorHostEnv::default()
        };
        let bridge = ThemeEditorBridge::new(ThemeFile::new(ThemeMeta::default()), env.clone());
        let mut rt = AppRuntime::new(ThemeEditorApp::new(bridge.clone()), Vec2::new(460.0, 760.0));
        let _ = rt.frame(1.0 / 60.0);

        let _ = rt.dispatch(AppEvent::Click {
            node: view::KEY_SHARE_BTN,
            pos: Vec2::ZERO,
            count: 1,
        });
        let expected_json = rt.app().controller().json_buffer().to_owned();
        assert!(!expected_json.trim().is_empty());
        assert_eq!(
            rt.context().clipboard_get().as_deref(),
            Some(expected_json.as_str())
        );
        assert_eq!(
            rt.context()
                .text_input_value(view::KEY_JSON_INPUT)
                .as_deref(),
            Some(expected_json.as_str())
        );
        let notice = rt.app().controller().notice().expect("clipboard notice");
        assert_eq!(notice.tone, ThemeEditorNoticeTone::Success);
        assert_eq!(
            notice.message,
            ThemeEditorStrings::EN_US.notice_share_copied
        );

        let mut zh_env = env;
        zh_env.locale = Locale::ZhCn;
        assert!(bridge.sync_host_environment(zh_env));
        rt.set_clipboard(Box::new(FailingClipboard));
        let _ = rt.dispatch(AppEvent::Click {
            node: view::KEY_SHARE_BTN,
            pos: Vec2::ZERO,
            count: 1,
        });
        let fallback_notice = rt
            .app()
            .controller()
            .notice()
            .expect("clipboard fallback notice");
        assert_eq!(fallback_notice.tone, ThemeEditorNoticeTone::Warning);
        assert!(fallback_notice.message.contains("剪贴板写入失败"));
        assert!(!rt.app().controller().json_buffer().trim().is_empty());
    }

    #[test]
    fn all_six_spacing_presets_roundtrip_and_sync_in_headless_view() {
        assert_eq!(FloatingSpacingPreset::ALL.len(), 6);
        let bridge = test_bridge();
        let mut rt = AppRuntime::new(ThemeEditorApp::new(bridge.clone()), Vec2::new(460.0, 900.0));
        rt.context_mut().set_theme(ThemeKind::Dark);
        let _ = rt.frame(1.0 / 60.0);

        let mut observed_insets = Vec::new();
        for (idx, preset) in FloatingSpacingPreset::ALL.iter().copied().enumerate() {
            let _ = rt.dispatch(AppEvent::Click {
                node: view::KEY_SPACING_PRESET_BASE + idx as u64,
                pos: Vec2::ZERO,
                count: 1,
            });
            let _ = rt.frame(1.0 / 60.0);
            assert_eq!(rt.app().controller().current_spacing_preset(), preset);
            assert_eq!(rt.app().controller().draft().metrics.preset, Some(preset));
            assert_eq!(
                rt.app().controller().draft().intents.spacing_preset,
                Some(preset)
            );
            observed_insets.push(rt.app().controller().resolved_metrics().edge_inset);

            assert!(
                rt.application_mut()
                    .controller_mut()
                    .handle_action(ThemeEditorAction::ExportJson)
            );
            let exported = rt.app().controller().json_buffer().to_owned();
            let mut roundtrip = ThemeEditorController::new(test_bridge());
            assert!(roundtrip.import_json(&exported));
            assert_eq!(roundtrip.current_spacing_preset(), preset);
            assert!(
                (roundtrip.resolved_metrics().edge_inset
                    - rt.app().controller().resolved_metrics().edge_inset)
                    .abs()
                    < 1e-4
            );
            assert!(rt.context().custom_palettes().is_none());
        }

        for pair in observed_insets.windows(2) {
            assert!(
                pair[0] < pair[1],
                "spacing presets should monotonically increase edge_inset: {observed_insets:?}"
            );
        }
    }

    #[test]
    fn accent_and_palette_overrides_validate_edit_reset_and_trigger_l1_safe_fix() {
        assert_eq!(
            parse_hex_srgb("#0078D4"),
            Ok([0.0, 120.0 / 255.0, 212.0 / 255.0, 1.0])
        );
        assert_eq!(
            parse_hex_srgb("  #0f8  "),
            Ok([0.0, 1.0, 136.0 / 255.0, 1.0])
        );
        assert_eq!(
            parse_hex_srgb("#11223380"),
            Ok([17.0 / 255.0, 34.0 / 255.0, 51.0 / 255.0, 128.0 / 255.0])
        );
        assert_eq!(parse_hex_srgb(""), Err(ColorParseError::Empty));
        assert_eq!(parse_hex_srgb("#GGGGGG"), Err(ColorParseError::InvalidHex));
        assert_eq!(parse_hex_srgb("#12345"), Err(ColorParseError::InvalidHex));
        assert_eq!(
            validate_srgb_rgba([1.2, 0.0, 0.0, 1.0]),
            Err(ColorParseError::OutOfRange)
        );
        assert_eq!(
            validate_srgb_rgba([f32::NAN, 0.0, 0.0, 1.0]),
            Err(ColorParseError::OutOfRange)
        );
        assert_eq!(
            format_srgb_hex([0.0, 120.0 / 255.0, 212.0 / 255.0, 1.0]),
            "#0078D4"
        );
        assert_eq!(
            format_srgb_hex([0.0, 120.0 / 255.0, 212.0 / 255.0, 128.0 / 255.0]),
            "#0078D480"
        );

        let bridge = test_bridge();
        let mut controller = ThemeEditorController::new(bridge.clone());

        assert!(!controller.has_accent_override());
        assert!(
            !controller.handle_action(ThemeEditorAction::ApplyAccentHex("not-a-hex".to_owned()))
        );
        assert_eq!(
            controller.notice().map(|n| n.tone),
            Some(ThemeEditorNoticeTone::Error)
        );
        assert!(!controller.has_accent_override());

        assert!(!controller.handle_action(ThemeEditorAction::SetAccentSrgb([1.5, 0.0, 0.0, 1.0])));
        assert_eq!(
            controller.notice().map(|n| n.tone),
            Some(ThemeEditorNoticeTone::Error)
        );

        assert!(controller.handle_action(ThemeEditorAction::ApplyAccentHex("#D97706".to_owned())));
        assert!(controller.has_accent_override());
        assert_eq!(controller.accent_hex_buffer(), "#D97706");
        assert!(controller.handle_action(ThemeEditorAction::ResetAccent));
        assert!(!controller.has_accent_override());

        assert!(
            !controller.handle_action(ThemeEditorAction::SetPaletteOverride {
                token: "NONE".to_owned(),
                rgba: [1.0, 1.0, 1.0, 1.0],
            })
        );
        assert_eq!(
            controller.notice().map(|n| n.tone),
            Some(ThemeEditorNoticeTone::Error)
        );
        assert!(
            !controller.handle_action(ThemeEditorAction::SetPaletteOverride {
                token: "UNKNOWN_TOKEN_XYZ".to_owned(),
                rgba: [1.0, 1.0, 1.0, 1.0],
            })
        );
        assert_eq!(
            controller.notice().map(|n| n.tone),
            Some(ThemeEditorNoticeTone::Error)
        );
        assert!(
            !controller.handle_action(ThemeEditorAction::SetPaletteOverride {
                token: "TEXT_PRIMARY".to_owned(),
                rgba: [-0.1, 0.2, 0.3, 1.0],
            })
        );
        assert_eq!(
            controller.notice().map(|n| n.tone),
            Some(ThemeEditorNoticeTone::Error)
        );

        assert!(
            controller.handle_action(ThemeEditorAction::ApplyPaletteOverrideHex {
                slot: PaletteOverrideSlot::TextPrimary,
                hex: "#1A1C20".to_owned(),
            })
        );
        assert!(controller.has_palette_override("TEXT_PRIMARY"));
        assert!(
            controller
                .diagnostics()
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_TEXT_CONTRAST),
            "expected L1 text contrast diagnostic after setting dark TEXT_PRIMARY on dark theme"
        );
        let safe_fix = controller
            .safe_fixes()
            .into_iter()
            .find(|fix| {
                matches!(
                    fix.action,
                    ThemeSafeFixAction::RestoreTextPrimaryContrast {
                        clear_overrides: true,
                        ..
                    }
                )
            })
            .expect("expected RestoreTextPrimaryContrast safe fix");

        assert!(controller.handle_action(ThemeEditorAction::ApplySafeFix {
            code: safe_fix.diagnostic_code,
            path: safe_fix.path,
        }));
        assert!(!controller.has_palette_override("TEXT_PRIMARY"));
        assert!(
            !controller
                .diagnostics()
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_TEXT_CONTRAST),
            "ApplySafeFix should resolve L1 text contrast diagnostic"
        );

        assert!(
            controller.handle_action(ThemeEditorAction::ApplyPaletteOverrideHex {
                slot: PaletteOverrideSlot::Surface,
                hex: "#20242B".to_owned(),
            })
        );
        assert!(
            controller.handle_action(ThemeEditorAction::ApplyPaletteOverrideHex {
                slot: PaletteOverrideSlot::Outline,
                hex: "#445566".to_owned(),
            })
        );
        assert!(controller.has_palette_override("SURFACE"));
        assert!(controller.has_palette_override("OUTLINE"));
        assert!(
            controller.handle_action(ThemeEditorAction::ResetPaletteOverride(
                "SURFACE".to_owned()
            ))
        );
        assert!(!controller.has_palette_override("SURFACE"));
        assert!(controller.has_palette_override("OUTLINE"));
        assert!(controller.handle_action(ThemeEditorAction::ResetAllPaletteOverrides));
        assert!(!controller.has_any_palette_overrides());
    }

    #[test]
    fn headless_view_accent_and_palette_inputs_apply_reset_and_keep_safe_theme_isolation() {
        let bridge = test_bridge();
        let mut rt = AppRuntime::new(ThemeEditorApp::new(bridge), Vec2::new(460.0, 960.0));
        rt.context_mut().set_theme(ThemeKind::Dark);
        let _ = rt.frame(1.0 / 60.0);

        rt.context_mut()
            .set_text_input_value(view::KEY_ACCENT_HEX_INPUT, "#7C3AED".to_owned());
        let _ = rt.dispatch(AppEvent::Click {
            node: view::KEY_ACCENT_APPLY_BTN,
            pos: Vec2::ZERO,
            count: 1,
        });
        assert!(rt.app().controller().has_accent_override());
        assert_eq!(rt.app().controller().accent_hex_buffer(), "#7C3AED");
        assert!(rt.context().custom_palettes().is_none());

        let text_slot = PaletteOverrideSlot::TextPrimary;
        let input_key = view::KEY_PALETTE_HEX_INPUT_BASE + text_slot.index() as u64;
        let apply_key = view::KEY_PALETTE_APPLY_BASE + text_slot.index() as u64;
        let reset_key = view::KEY_PALETTE_RESET_BASE + text_slot.index() as u64;

        rt.context_mut()
            .set_text_input_value(input_key, "#1A1C20".to_owned());
        let _ = rt.dispatch(AppEvent::Click {
            node: apply_key,
            pos: Vec2::ZERO,
            count: 1,
        });
        assert!(rt.app().controller().has_palette_override("TEXT_PRIMARY"));
        assert!(
            rt.app()
                .controller()
                .diagnostics()
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_TEXT_CONTRAST)
        );
        assert!(rt.context().custom_palettes().is_none());

        let _ = rt.dispatch(AppEvent::Click {
            node: reset_key,
            pos: Vec2::ZERO,
            count: 1,
        });
        assert!(!rt.app().controller().has_palette_override("TEXT_PRIMARY"));
        assert!(rt.context().custom_palettes().is_none());

        let _ = rt.dispatch(AppEvent::Click {
            node: view::KEY_ACCENT_RESET_BTN,
            pos: Vec2::ZERO,
            count: 1,
        });
        assert!(!rt.app().controller().has_accent_override());
        assert!(rt.context().custom_palettes().is_none());
    }
}
