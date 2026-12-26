use unbound_app::appearance::{AppearanceCaps, AppearanceDiff, BackdropChannel, WindowAppearance};
use unbound_platform::WindowBackdropMaterial;
use unbound_theme::ThemeKind;

const CAPS_WIN11_NATIVE_OK: AppearanceCaps = AppearanceCaps::new(Some(22621), true, true);

#[test]
fn default_config_closed_produces_initial_dark_mode_and_no_backdrop_channel() {
    let mut appearance = WindowAppearance::new();
    let diff = appearance.set(None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);

    assert_eq!(
        diff,
        AppearanceDiff {
            channel: None,
            dark_mode: Some(true),
            clear_alpha: None,
        }
    );
    assert!(diff.has_changes());
    assert_eq!(appearance.applied_clear_alpha(), 1.0);

    let d2 = appearance.set(None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert_eq!(
        d2,
        AppearanceDiff {
            channel: None,
            dark_mode: None,
            clear_alpha: None,
        }
    );
    assert!(!d2.has_changes());
}

#[test]
fn mica_intent_produces_dwm_write_and_initial_dark_mode() {
    let mut appearance = WindowAppearance::new();
    let diff = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );

    assert_eq!(
        diff,
        AppearanceDiff {
            channel: Some(BackdropChannel::Dwm(WindowBackdropMaterial::Mica)),
            dark_mode: Some(true),
            clear_alpha: Some(0.0),
        }
    );
    assert!(diff.has_changes());
    assert_eq!(appearance.applied_clear_alpha(), 0.0);
}

#[test]
fn duplicate_sync_produces_no_writes() {
    let mut appearance = WindowAppearance::new();
    let first = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert!(first.has_changes());

    let second = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert_eq!(
        second,
        AppearanceDiff {
            channel: None,
            dark_mode: None,
            clear_alpha: None,
        }
    );
    assert!(!second.has_changes());
}

#[test]
fn non_premultiplied_surface_clamps_clear_alpha_and_no_material() {
    let mut appearance = WindowAppearance::new();
    let caps_non_premultiplied = AppearanceCaps::new(Some(22621), false, true);

    let diff = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        caps_non_premultiplied,
        ThemeKind::Dark,
    );

    assert_eq!(
        diff,
        AppearanceDiff {
            channel: None,
            dark_mode: Some(true),
            clear_alpha: None,
        }
    );
    assert!(diff.has_changes());
    assert_eq!(appearance.applied_clear_alpha(), 1.0);

    let d2 = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        caps_non_premultiplied,
        ThemeKind::Dark,
    );
    assert!(!d2.has_changes());
}

#[test]
fn insufficient_build_number_produces_no_material() {
    let mut appearance = WindowAppearance::new();
    let caps_win10 = AppearanceCaps::new(Some(19045), true, true);

    let diff = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        caps_win10,
        ThemeKind::Dark,
    );

    assert_eq!(
        diff,
        AppearanceDiff {
            channel: None,
            dark_mode: Some(true),
            clear_alpha: None,
        }
    );
    assert!(diff.has_changes());
    assert_eq!(appearance.applied_clear_alpha(), 1.0);

    let d2 = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        caps_win10,
        ThemeKind::Dark,
    );
    assert!(!d2.has_changes());
}

#[test]
fn theme_flip_only_emits_dark_mode() {
    let mut appearance = WindowAppearance::new();
    let first = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert_eq!(first.dark_mode, Some(true));

    let diff = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Light,
    );

    assert_eq!(
        diff,
        AppearanceDiff {
            channel: None,
            dark_mode: Some(false),
            clear_alpha: None,
        }
    );
}

#[test]
fn accent_tint_intent_only_emits_accent_channel() {
    let mut appearance = WindowAppearance::new();
    let tint_argb = 0xCCD07800;
    let diff = appearance.set_accent_tint(tint_argb, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);

    assert_eq!(
        diff,
        AppearanceDiff {
            channel: Some(BackdropChannel::AccentTint(tint_argb)),
            dark_mode: Some(true),
            clear_alpha: Some(0.0),
        }
    );
}

#[test]
fn channel_switching_dwm_to_accent_to_dwm() {
    let mut appearance = WindowAppearance::new();
    let tint_argb = 0xCCD07800;

    let d1 = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert_eq!(
        d1.channel,
        Some(BackdropChannel::Dwm(WindowBackdropMaterial::Mica))
    );

    let d2 = appearance.set_accent_tint(tint_argb, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert_eq!(d2.channel, Some(BackdropChannel::AccentTint(tint_argb)));

    let d3 = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert_eq!(
        d3.channel,
        Some(BackdropChannel::Dwm(WindowBackdropMaterial::Mica))
    );
}

#[test]
fn runtime_disable_emits_off_and_restores_clear_alpha() {
    let mut appearance = WindowAppearance::new();

    let d1 = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert!(d1.has_changes());

    let d2 = appearance.set(None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert_eq!(
        d2,
        AppearanceDiff {
            channel: Some(BackdropChannel::Off),
            dark_mode: None,
            clear_alpha: Some(1.0),
        }
    );
    assert_eq!(appearance.applied_clear_alpha(), 1.0);

    let d3 = appearance.set(None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert!(!d3.has_changes());
}

#[test]
fn explicit_host_clear_alpha_overridden_when_intent_active() {
    let mut appearance = WindowAppearance::new();
    appearance.set_host_clear_alpha(0.5);

    let d1 = appearance.set(None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert_eq!(d1.clear_alpha, Some(0.5));
    assert_eq!(d1.dark_mode, Some(true));
    assert_eq!(appearance.applied_clear_alpha(), 0.5);

    let d2 = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert_eq!(d2.clear_alpha, Some(0.0));
    assert_eq!(d2.dark_mode, None);
    assert_eq!(appearance.applied_clear_alpha(), 0.0);

    let d3 = appearance.set(None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert_eq!(d3.clear_alpha, Some(0.5));
    assert_eq!(d3.dark_mode, None);
    assert_eq!(appearance.applied_clear_alpha(), 0.5);
}

#[test]
fn none_variant_same_as_none_option() {
    let mut appearance = WindowAppearance::new();
    let diff = appearance.set(
        Some(WindowBackdropMaterial::None),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );

    assert_eq!(
        diff,
        AppearanceDiff {
            channel: None,
            dark_mode: Some(true),
            clear_alpha: None,
        }
    );
    assert_eq!(appearance.applied_clear_alpha(), 1.0);
}

#[test]
fn runtime_continuous_material_switching_and_deduplication() {
    let mut appearance = WindowAppearance::new();

    let d1 = appearance.set(
        Some(WindowBackdropMaterial::System),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert_eq!(
        d1,
        AppearanceDiff {
            channel: Some(BackdropChannel::Dwm(WindowBackdropMaterial::System)),
            dark_mode: Some(true),
            clear_alpha: Some(0.0),
        }
    );

    let d2 = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert_eq!(
        d2,
        AppearanceDiff {
            channel: Some(BackdropChannel::Dwm(WindowBackdropMaterial::Mica)),
            dark_mode: None,
            clear_alpha: None,
        }
    );

    let d3 = appearance.set(
        Some(WindowBackdropMaterial::Tabbed),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert_eq!(
        d3,
        AppearanceDiff {
            channel: Some(BackdropChannel::Dwm(WindowBackdropMaterial::Tabbed)),
            dark_mode: None,
            clear_alpha: None,
        }
    );

    let d4 = appearance.set(
        Some(WindowBackdropMaterial::Acrylic),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert_eq!(
        d4,
        AppearanceDiff {
            channel: Some(BackdropChannel::Dwm(WindowBackdropMaterial::Acrylic)),
            dark_mode: None,
            clear_alpha: None,
        }
    );

    let d5 = appearance.set(
        Some(WindowBackdropMaterial::Acrylic),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert!(!d5.has_changes());

    let d6 = appearance.set(None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert_eq!(
        d6,
        AppearanceDiff {
            channel: Some(BackdropChannel::Off),
            dark_mode: None,
            clear_alpha: Some(1.0),
        }
    );

    let d7 = appearance.set(None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert!(!d7.has_changes());

    let d8 = appearance.set(
        Some(WindowBackdropMaterial::None),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert!(!d8.has_changes());

    let d9 = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert_eq!(
        d9,
        AppearanceDiff {
            channel: Some(BackdropChannel::Dwm(WindowBackdropMaterial::Mica)),
            dark_mode: None,
            clear_alpha: Some(0.0),
        }
    );

    let d10 = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert!(!d10.has_changes());
}

#[test]
fn accent_policy_unavailable_does_not_fallback_to_dwm_acrylic() {
    let mut appearance = WindowAppearance::new();
    let caps_no_accent = AppearanceCaps::new(Some(22621), true, false);
    let tint_argb = 0xCCD07800;

    let diff = appearance.set_accent_tint(tint_argb, caps_no_accent, ThemeKind::Dark);
    assert_eq!(diff.channel, None);
    assert_eq!(diff.dark_mode, Some(true));
    assert_eq!(appearance.applied_clear_alpha(), 1.0);

    let d0 = appearance.set_accent_tint(tint_argb, caps_no_accent, ThemeKind::Dark);
    assert!(!d0.has_changes());

    let d1 = appearance.set(
        Some(WindowBackdropMaterial::Mica),
        caps_no_accent,
        ThemeKind::Dark,
    );
    assert_eq!(
        d1.channel,
        Some(BackdropChannel::Dwm(WindowBackdropMaterial::Mica))
    );

    let d2 = appearance.set_accent_tint(tint_argb, caps_no_accent, ThemeKind::Dark);
    assert_eq!(d2.channel, Some(BackdropChannel::Off));
    assert_eq!(d2.clear_alpha, Some(1.0));
    assert_ne!(
        d2.channel,
        Some(BackdropChannel::Dwm(WindowBackdropMaterial::Acrylic))
    );
}

struct DummyApp;
impl unbound_app::Application for DummyApp {
    type State = ();
    fn init(&mut self, _ctx: &mut unbound_app::AppContext) -> Self::State {}
    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: unbound_app::AppEvent,
        _ctx: &mut unbound_app::AppContext,
    ) -> unbound_app::EventOutcome {
        unbound_app::EventOutcome::new(unbound_app::DirtyFlags::NONE)
    }
    fn view(&mut self, _state: &Self::State, _view: &mut unbound_app::ViewBuilder<'_>) {}
}

#[test]
fn app_runtime_backdrop_apis_roundtrip() {
    use unbound_app::AppRuntime;
    use unbound_math::Vec2;

    let mut runtime = AppRuntime::new(DummyApp, Vec2::new(800.0, 600.0));
    assert_eq!(runtime.backdrop(), None);

    runtime.set_backdrop(Some(WindowBackdropMaterial::Mica));
    assert_eq!(runtime.backdrop(), Some(WindowBackdropMaterial::Mica));

    runtime.set_backdrop(Some(WindowBackdropMaterial::Acrylic));
    assert_eq!(runtime.backdrop(), Some(WindowBackdropMaterial::Acrylic));

    runtime.set_backdrop(None);
    assert_eq!(runtime.backdrop(), None);

    runtime.set_backdrop(Some(WindowBackdropMaterial::System));
    assert_eq!(runtime.backdrop(), Some(WindowBackdropMaterial::System));

    runtime.set_backdrop(Some(WindowBackdropMaterial::Tabbed));
    assert_eq!(runtime.backdrop(), Some(WindowBackdropMaterial::Tabbed));

    runtime.set_backdrop(Some(WindowBackdropMaterial::None));
    assert_eq!(runtime.backdrop(), Some(WindowBackdropMaterial::None));
}

#[test]
fn selection_intent_native_to_self_drawn_and_back() {
    use unbound_backdrop::{BackdropSelection, BackdropSource, MaterialKind};

    let mut appearance = WindowAppearance::new();

    let native_sel = BackdropSelection::new(MaterialKind::Mica, BackdropSource::Native);
    let d1 = appearance.set_selection(native_sel, None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert_eq!(
        d1,
        AppearanceDiff {
            channel: Some(BackdropChannel::Dwm(WindowBackdropMaterial::Mica)),
            dark_mode: Some(true),
            clear_alpha: Some(0.0),
        }
    );
    assert_eq!(appearance.applied_clear_alpha(), 0.0);

    let d2 = appearance.set_selection(native_sel, None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert!(!d2.has_changes());

    let self_drawn_sel = BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn);
    let d3 = appearance.set_selection(self_drawn_sel, None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert_eq!(
        d3,
        AppearanceDiff {
            channel: Some(BackdropChannel::Off),
            dark_mode: None,
            clear_alpha: Some(1.0),
        }
    );
    assert_eq!(appearance.applied_clear_alpha(), 1.0);

    let d4 = appearance.set_selection(self_drawn_sel, None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert!(!d4.has_changes());

    let d5 = appearance.set_selection(native_sel, None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert_eq!(
        d5,
        AppearanceDiff {
            channel: Some(BackdropChannel::Dwm(WindowBackdropMaterial::Mica)),
            dark_mode: None,
            clear_alpha: Some(0.0),
        }
    );
    assert_eq!(appearance.applied_clear_alpha(), 0.0);

    let off_sel = BackdropSelection::new(MaterialKind::None, BackdropSource::Auto);
    let d6 = appearance.set_selection(off_sel, None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert_eq!(
        d6,
        AppearanceDiff {
            channel: Some(BackdropChannel::Off),
            dark_mode: None,
            clear_alpha: Some(1.0),
        }
    );
    assert_eq!(appearance.applied_clear_alpha(), 1.0);
}

#[test]
fn selection_intent_accent_tint_roundtrip() {
    use unbound_backdrop::{BackdropSelection, BackdropSource, MaterialKind};

    let mut appearance = WindowAppearance::new();
    let tint = 0xCCD07800;
    let sel = BackdropSelection::new(MaterialKind::AcrylicTint, BackdropSource::Native);

    let d1 = appearance.set_selection(sel, Some(tint), CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert_eq!(
        d1,
        AppearanceDiff {
            channel: Some(BackdropChannel::AccentTint(tint)),
            dark_mode: Some(true),
            clear_alpha: Some(0.0),
        }
    );
    assert_eq!(appearance.applied_clear_alpha(), 0.0);

    let d2 = appearance.set_selection(sel, Some(tint), CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert!(!d2.has_changes());
}

#[test]
fn normal_window_without_backdrop_synchronizes_dark_mode_and_theme_flips() {
    let mut appearance = WindowAppearance::new();

    let d1 = appearance.set(None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert_eq!(d1.channel, None);
    assert_eq!(d1.dark_mode, Some(true));
    assert_eq!(d1.clear_alpha, None);

    let d2 = appearance.set(None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert_eq!(d2.dark_mode, None);
    assert!(!d2.has_changes());

    let d3 = appearance.set(None, CAPS_WIN11_NATIVE_OK, ThemeKind::Light);
    assert_eq!(d3.channel, None);
    assert_eq!(d3.dark_mode, Some(false));

    let d4 = appearance.set(None, CAPS_WIN11_NATIVE_OK, ThemeKind::Dark);
    assert_eq!(d4.channel, None);
    assert_eq!(d4.dark_mode, Some(true));
}

#[test]
fn apply_appearance_diff_to_platform_safe_with_null_hwnd() {
    use unbound_app::apply_appearance_diff_to_platform;

    let diff = AppearanceDiff {
        channel: Some(BackdropChannel::Dwm(WindowBackdropMaterial::Mica)),
        dark_mode: Some(true),
        clear_alpha: Some(0.0),
    };
    apply_appearance_diff_to_platform(&diff, 0);

    let diff_off = AppearanceDiff {
        channel: Some(BackdropChannel::Off),
        dark_mode: Some(false),
        clear_alpha: Some(1.0),
    };
    apply_appearance_diff_to_platform(&diff_off, 0);
}

#[test]
fn transparent_backdrop_switches_cleanly_with_mica_tabbed_and_none() {
    let mut appearance = WindowAppearance::new();

    let d1 = appearance.set(
        Some(WindowBackdropMaterial::Transparent),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert_eq!(
        d1.channel,
        Some(BackdropChannel::Dwm(WindowBackdropMaterial::Transparent))
    );
    assert_eq!(d1.clear_alpha, Some(0.0));

    let d2 = appearance.set(
        Some(WindowBackdropMaterial::Tabbed),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert_eq!(
        d2.channel,
        Some(BackdropChannel::Dwm(WindowBackdropMaterial::Tabbed))
    );
    assert_eq!(d2.clear_alpha, None);

    let d3 = appearance.set(
        Some(WindowBackdropMaterial::Transparent),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert_eq!(
        d3.channel,
        Some(BackdropChannel::Dwm(WindowBackdropMaterial::Transparent))
    );
    assert_eq!(d3.clear_alpha, None);

    let d4 = appearance.set(
        Some(WindowBackdropMaterial::None),
        CAPS_WIN11_NATIVE_OK,
        ThemeKind::Dark,
    );
    assert_eq!(d4.channel, Some(BackdropChannel::Off));
    assert_eq!(d4.clear_alpha, Some(1.0));
}
