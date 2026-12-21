//! Spec #2135 / #2138 / ADR-0142 contract tests for `unbound-settings`:
//! 1. Built-in `Appearance` page keeps ordinary `SettingsCard` rows at `17px` right inset,
//!    keeps `SettingsExpander` header rows at `45px` right inset (offset by the `28px` chevron slot),
//!    and converges `SelectDesc` controls to `SETTINGS_SELECT_WIDTH (200.0)`.
//! 2. Declarative `ControlSpec::{Select, Slider, TextInput, SecretInput}` rows naturally
//!    consume the semantic trailing slot widths (`SETTINGS_SELECT_WIDTH`, `SETTINGS_SLIDER_WIDTH`,
//!    `SETTINGS_INPUT_WIDTH`) on the `17px` ordinary card baseline.

use serde_json::json;
use unbound_app::i18n::Locale;
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_math::Vec2;
use unbound_settings::{
    BuiltinSettingsModule, ControlSpec, NoopSettingsHooks, SETTINGS_SELECT_ACCENT_MODE_KEY,
    SETTINGS_SELECT_CORNER_PRESET_KEY, SETTINGS_SELECT_SURFACE_STYLE_KEY,
    SETTINGS_SELECT_TAB_WIDTH_MODE_KEY, SettingDefinition, SettingSurface, SettingValueType,
    SettingsModuleDescriptor, SettingsModuleId, SettingsRegistry, SettingsStore,
    SettingsViewConfig, SettingsViewState, declarative_control_key, render_settings_view,
};
use unbound_settings_core::{LocalizedText as CoreLocalizedText, SelectOption};
use unbound_theme::typography::geometry as geo;
use unbound_widgets::FluentIcon;

struct BuiltinAppearanceAlignmentApp;

struct BuiltinAppearanceState {
    settings: SettingsStore,
    view: SettingsViewState,
    registry: SettingsRegistry,
}

impl Application for BuiltinAppearanceAlignmentApp {
    type State = BuiltinAppearanceState;

    fn init(&mut self, _: &mut AppContext) -> Self::State {
        let mut view = SettingsViewState::default();
        view.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance);
        BuiltinAppearanceState {
            settings: SettingsStore::new(),
            view,
            registry: SettingsRegistry::with_default_modules(),
        }
    }

    fn reduce(&mut self, _: &mut Self::State, event: AppEvent, _: &mut AppContext) -> EventOutcome {
        let dirty = match event {
            AppEvent::Resize { .. } => DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT),
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let cfg = SettingsViewConfig::new(Locale::EnUs);
        let mut vs = state.view.clone();
        let mut hooks = NoopSettingsHooks;
        render_settings_view(
            ui,
            0x2138_0001,
            &cfg,
            &state.settings,
            &mut vs,
            &state.registry,
            &mut hooks,
        );
    }
}

#[test]
fn builtin_appearance_page_keeps_17px_cards_45px_expanders_and_select_width() {
    let mut rt = AppRuntime::new(BuiltinAppearanceAlignmentApp, Vec2::new(1280.0, 1200.0));
    let _ = rt.frame(1.0 / 60.0);

    let surface_rect = rt
        .widget_rect(SETTINGS_SELECT_SURFACE_STYLE_KEY)
        .expect("surface style select rect");
    let accent_rect = rt
        .widget_rect(SETTINGS_SELECT_ACCENT_MODE_KEY)
        .expect("accent mode expander header select rect");
    let corner_rect = rt
        .widget_rect(SETTINGS_SELECT_CORNER_PRESET_KEY)
        .expect("corner preset expander header select rect");
    let tab_width_rect = rt
        .widget_rect(SETTINGS_SELECT_TAB_WIDTH_MODE_KEY)
        .expect("tab width mode select rect");

    // Ordinary SettingsCard rows stay at 17px right inset, matching each other.
    assert!(
        (tab_width_rect.max().x - surface_rect.max().x).abs() <= 1.0,
        "tab_width_mode trailing right edge ({:.2}) must match surface_style ({:.2}) on 17px baseline",
        tab_width_rect.max().x,
        surface_rect.max().x
    );
    // SettingsExpander header rows keep the 45px inset (28px left of ordinary 17px cards).
    let expected_chevron_offset =
        geo::SETTINGS_TRAILING_EXPANDER_INSET - geo::SETTINGS_TRAILING_INSET;
    for (name, rect) in [("accent_mode", accent_rect), ("corner_preset", corner_rect)] {
        assert!(
            ((surface_rect.max().x - rect.max().x) - expected_chevron_offset).abs() <= 1.0,
            "{name} trailing right edge ({:.2}) must be {expected_chevron_offset:.1}px left of surface_style ({:.2})",
            rect.max().x,
            surface_rect.max().x
        );
    }

    // All four Select controls in the settings trailing slot must converge to SETTINGS_SELECT_WIDTH.
    for (name, rect) in [
        ("surface_style", surface_rect),
        ("accent_mode", accent_rect),
        ("corner_preset", corner_rect),
        ("tab_width_mode", tab_width_rect),
    ] {
        assert!(
            (rect.width() - geo::SETTINGS_SELECT_WIDTH).abs() <= 1.0,
            "{name} width ({:.2}) must equal SETTINGS_SELECT_WIDTH ({:.2})",
            rect.width(),
            geo::SETTINGS_SELECT_WIDTH
        );
    }
}

const DECL_MODULE_ID: &str = "adr_0142_declarative_sizing";

struct DeclarativeSizingApp;

struct DeclarativeSizingState {
    settings: SettingsStore,
    view: SettingsViewState,
    registry: SettingsRegistry,
}

impl Application for DeclarativeSizingApp {
    type State = DeclarativeSizingState;

    fn init(&mut self, _: &mut AppContext) -> Self::State {
        let mut settings = SettingsStore::new();
        let surface = SettingSurface::SettingsPage {
            module_id: DECL_MODULE_ID.to_owned(),
            subpage_id: None,
            section_id: None,
        };
        let defs = vec![
            SettingDefinition::new(
                "sizing.select",
                DECL_MODULE_ID,
                SettingValueType::String,
                json!("short"),
                CoreLocalizedText::new("Profile mode"),
                ControlSpec::Select {
                    options: vec![
                        SelectOption::new("short", CoreLocalizedText::new("Short")),
                        SelectOption::new(
                            "long",
                            CoreLocalizedText::new(
                                "Extraordinary long option text for width clamp",
                            ),
                        ),
                    ],
                },
            )
            .with_surface(surface.clone()),
            SettingDefinition::new(
                "sizing.slider",
                DECL_MODULE_ID,
                SettingValueType::Float,
                json!(50.0),
                CoreLocalizedText::new("Opacity"),
                ControlSpec::Slider {
                    min: 0.0,
                    max: 100.0,
                    step: 5.0,
                    unit: Some("%".to_owned()),
                },
            )
            .with_surface(surface.clone()),
            SettingDefinition::new(
                "sizing.text",
                DECL_MODULE_ID,
                SettingValueType::String,
                json!("example"),
                CoreLocalizedText::new("Endpoint host"),
                ControlSpec::TextInput {
                    placeholder: Some(CoreLocalizedText::new("Enter host")),
                },
            )
            .with_surface(surface.clone()),
            SettingDefinition::new(
                "sizing.secret",
                DECL_MODULE_ID,
                SettingValueType::String,
                json!(""),
                CoreLocalizedText::new("Access token"),
                ControlSpec::SecretInput {
                    placeholder: Some(CoreLocalizedText::new("Enter token")),
                },
            )
            .with_surface(surface),
        ];
        for def in defs {
            settings.register_definition(def);
        }

        let mut registry = SettingsRegistry::with_default_modules();
        registry.register_module(SettingsModuleDescriptor::new(
            SettingsModuleId::Custom(DECL_MODULE_ID.to_owned()),
            CoreLocalizedText::new("Declarative Sizing"),
            CoreLocalizedText::new("ADR-0142 sizing contract"),
            FluentIcon::Settings,
        ));

        let mut view = SettingsViewState::default();
        view.active_module = SettingsModuleId::Custom(DECL_MODULE_ID.to_owned());

        DeclarativeSizingState {
            settings,
            view,
            registry,
        }
    }

    fn reduce(&mut self, _: &mut Self::State, event: AppEvent, _: &mut AppContext) -> EventOutcome {
        let dirty = match event {
            AppEvent::Resize { .. } => DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT),
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let cfg = SettingsViewConfig::new(Locale::EnUs);
        let mut vs = state.view.clone();
        let mut hooks = NoopSettingsHooks;
        render_settings_view(
            ui,
            0x2138_0002,
            &cfg,
            &state.settings,
            &mut vs,
            &state.registry,
            &mut hooks,
        );
    }
}

#[test]
fn declarative_settings_controls_consume_slot_widths_and_17px_baseline() {
    let mut rt = AppRuntime::new(DeclarativeSizingApp, Vec2::new(1280.0, 960.0));
    let _ = rt.frame(1.0 / 60.0);

    let select_rect = rt
        .widget_rect(declarative_control_key("sizing.select"))
        .expect("declarative select rect");
    let slider_rect = rt
        .widget_rect(declarative_control_key("sizing.slider"))
        .expect("declarative slider rect");
    let text_rect = rt
        .widget_rect(declarative_control_key("sizing.text"))
        .expect("declarative text input rect");
    let secret_rect = rt
        .widget_rect(declarative_control_key("sizing.secret"))
        .expect("declarative secret input rect");

    assert!(
        (select_rect.width() - geo::SETTINGS_SELECT_WIDTH).abs() <= 1.0,
        "declarative select width ({:.2}) must equal SETTINGS_SELECT_WIDTH ({:.2})",
        select_rect.width(),
        geo::SETTINGS_SELECT_WIDTH
    );
    assert!(
        (slider_rect.width() - geo::SETTINGS_SLIDER_WIDTH).abs() <= 1.0,
        "declarative slider width ({:.2}) must equal SETTINGS_SLIDER_WIDTH ({:.2})",
        slider_rect.width(),
        geo::SETTINGS_SLIDER_WIDTH
    );
    assert!(
        (text_rect.width() - geo::SETTINGS_INPUT_WIDTH).abs() <= 1.0,
        "declarative text input width ({:.2}) must equal SETTINGS_INPUT_WIDTH ({:.2})",
        text_rect.width(),
        geo::SETTINGS_INPUT_WIDTH
    );
    assert!(
        (secret_rect.width() - geo::SETTINGS_INPUT_WIDTH).abs() <= 1.0,
        "declarative secret input width ({:.2}) must equal SETTINGS_INPUT_WIDTH ({:.2})",
        secret_rect.width(),
        geo::SETTINGS_INPUT_WIDTH
    );

    // All four declarative trailing controls must align to the exact same right edge.
    for (name, rect) in [
        ("slider", slider_rect),
        ("text_input", text_rect),
        ("secret_input", secret_rect),
    ] {
        assert!(
            (rect.max().x - select_rect.max().x).abs() <= 1.0,
            "declarative {name} right edge ({:.2}) must match select right edge ({:.2})",
            rect.max().x,
            select_rect.max().x
        );
    }
}
