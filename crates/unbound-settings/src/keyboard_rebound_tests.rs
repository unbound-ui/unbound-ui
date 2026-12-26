use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, KeyboardA11yHarness,
    Modifiers, ViewBuilder,
};
use unbound_theme::{CornerPreset, SurfaceStyle};

use crate::{
    BuiltinSettingsModule, SETTINGS_EXPANDER_CORNER_KEY, SETTINGS_SELECT_SURFACE_STYLE_KEY,
    SETTINGS_SLIDER_CORNER_N_KEY, SettingsActionDecoder, SettingsEvent, SettingsRegistry,
    SettingsStore, SettingsViewConfig, SettingsViewState, apply_event, encode_action_key,
    view::{SETTINGS_EXPANDER_ACCENT_KEY, render_builtin_module_cards},
};

struct SettingsKeyboardState {
    settings: SettingsStore,
    view_state: SettingsViewState,
    registry: SettingsRegistry,
    applied_events: Vec<SettingsEvent>,
}

struct AppearanceSettingsApp;

impl Application for AppearanceSettingsApp {
    type State = SettingsKeyboardState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        SettingsKeyboardState {
            settings: SettingsStore::default(),
            view_state: SettingsViewState::default(),
            registry: SettingsRegistry::with_default_modules(),
            applied_events: Vec::new(),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        let prev_n = state.view_state.corner_custom_n_input;
        SettingsActionDecoder::sync_text_inputs(
            ctx,
            &mut state.view_state,
            &state.registry,
            &crate::SettingsViewConfig::default(),
        );
        if (state.view_state.corner_custom_n_input - prev_n).abs() > 1e-4 {
            let ev = SettingsEvent::CornerCustomNChanged(state.view_state.corner_custom_n_input);
            apply_event(&mut state.settings, &mut state.view_state, &ev);
            state.applied_events.push(ev);
        }
        match event {
            AppEvent::Click { node, .. } => {
                if let Some(ev) = ctx.take_action::<SettingsEvent>(node) {
                    apply_event(&mut state.settings, &mut state.view_state, &ev);
                    state.applied_events.push(ev);
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
                if let Some(ev) = SettingsActionDecoder::decode(
                    node,
                    &state.settings,
                    &mut state.view_state,
                    &state.registry,
                ) {
                    apply_event(&mut state.settings, &mut state.view_state, &ev);
                    state.applied_events.push(ev);
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
                EventOutcome::new(DirtyFlags::ALL)
            }
            _ => EventOutcome::default(),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let cfg = SettingsViewConfig::default();
        render_builtin_module_cards(
            ui,
            0x5E77_1487,
            BuiltinSettingsModule::Appearance,
            &cfg,
            &state.settings,
            &state.view_state,
            &state.registry,
        );
    }
}

#[test]
fn settings_controlled_select_expander_slider_and_bind_action_zero_rebound() {
    const TITLE_BAR_ACCENT_SWITCH_KEY: u64 = encode_action_key(0x0018, 0);

    let bare = Modifiers::default();
    let mut h = KeyboardA11yHarness::new(AppearanceSettingsApp, 960, 1200);
    let _ = h.settle_frame();

    if !h
        .state()
        .view_state
        .is_section_expanded("appearance.accent")
    {
        h.runtime_mut()
            .focus_node(Some(SETTINGS_EXPANDER_ACCENT_KEY));
        let _ = h.enter();
        let _ = h.settle_frame();
    }
    assert!(
        h.state()
            .view_state
            .is_section_expanded("appearance.accent"),
        "Accent SettingsExpander must open on keyboard Enter"
    );
    let initial_title_bar_accent = h.state().settings.builtin().appearance.title_bar_accent;
    h.runtime_mut()
        .focus_node(Some(TITLE_BAR_ACCENT_SWITCH_KEY));
    let _ = h.space();
    let _ = h.settle_frame();
    assert_eq!(
        h.state().settings.builtin().appearance.title_bar_accent,
        !initial_title_bar_accent,
        "Switch keyboard activation must emit bind_action SettingsEvent::ShowAccentOnTitleBarChanged"
    );
    h.step_frames(3, 1.0 / 60.0);
    assert_eq!(
        h.state().settings.builtin().appearance.title_bar_accent,
        !initial_title_bar_accent,
        "Controlled Switch bound via bind_action must not rebound after subsequent sync_state frames"
    );

    let initial_surface = crate::store_surface_style(&h.state().settings);
    h.runtime_mut()
        .focus_node(Some(SETTINGS_SELECT_SURFACE_STYLE_KEY));
    let _ = h.enter();
    let _ = h.settle_frame();
    let _ = h.key_tap(AppKey::Down, bare);
    let _ = h.enter();
    let _ = h.settle_frame();
    let next_surface = crate::store_surface_style(&h.state().settings);
    assert_ne!(
        next_surface, initial_surface,
        "Select keyboard commit must update business model via select_action"
    );
    assert_eq!(next_surface, SurfaceStyle::Solid);
    h.step_frames(3, 1.0 / 60.0);
    assert_eq!(
        crate::store_surface_style(&h.state().settings),
        next_surface,
        "Controlled Select must not rebound on subsequent sync_state frames"
    );

    let was_expanded = h
        .state()
        .view_state
        .is_section_expanded("appearance.corner_system");
    h.runtime_mut()
        .focus_node(Some(SETTINGS_EXPANDER_CORNER_KEY));
    let _ = h.enter();
    let _ = h.settle_frame();
    let now_expanded = h
        .state()
        .view_state
        .is_section_expanded("appearance.corner_system");
    assert_ne!(
        now_expanded, was_expanded,
        "SettingsExpander keyboard Enter must toggle expanded state"
    );
    if !now_expanded {
        let _ = h.enter();
        let _ = h.settle_frame();
    }
    assert!(
        h.state()
            .view_state
            .is_section_expanded("appearance.corner_system")
    );
    h.step_frames(3, 1.0 / 60.0);
    assert!(
        h.state()
            .view_state
            .is_section_expanded("appearance.corner_system"),
        "SettingsExpander must stay expanded without rebounding across frames"
    );

    let initial_n = crate::store_corner_settings(&h.state().settings).effective_n();
    h.runtime_mut()
        .focus_node(Some(SETTINGS_SLIDER_CORNER_N_KEY));
    let _ = h.key_tap(AppKey::Right, bare);
    let _ = h.key_tap(AppKey::Right, bare);
    let _ = h.settle_frame();
    let updated_n = crate::store_corner_settings(&h.state().settings).effective_n();
    assert!(
        updated_n > initial_n + 0.05,
        "Slider keyboard ArrowRight must advance curvature_n: initial={initial_n}, updated={updated_n}"
    );
    assert_eq!(
        crate::store_corner_settings(&h.state().settings).preset,
        CornerPreset::Custom
    );
    h.step_frames(3, 1.0 / 60.0);
    assert!(
        (crate::store_corner_settings(&h.state().settings).effective_n() - updated_n).abs() < 1e-3,
        "Controlled Slider value must not rebound after subsequent sync_state frames"
    );
}
