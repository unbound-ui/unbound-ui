pub mod model;
pub mod view;

pub use model::{
    ThemeEditorAction, ThemeEditorController, ThemeEditorNotice, ThemeEditorNoticeTone,
    ThemeEditorSection, host_theme_label, preset_label, spacing_preset_label, surface_style_label,
    tab_active_style_label,
};
pub use view::{ThemeEditorApp, ThemeEditorHeaderBarWidget, create_theme_editor_app_factory};

#[cfg(test)]
mod tests {
    use unbound_app::AppRuntime;
    use unbound_app::theme_editor_window::{ThemeEditorBridge, ThemeEditorHostEnv};
    use unbound_math::Vec2;
    use unbound_theme::{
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
}
