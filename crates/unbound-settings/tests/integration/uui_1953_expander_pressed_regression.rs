use unbound_anim::MotionPolicy;
use unbound_app::i18n::Locale;
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_settings::{
    BuiltinSettingsModule, NoopSettingsHooks, SETTINGS_EXPANDER_ACCENT_KEY,
    SETTINGS_SELECT_ACCENT_MODE_KEY, SettingsActionDecoder, SettingsModuleId, SettingsRegistry,
    SettingsStore, SettingsViewConfig, SettingsViewState, apply_event, render_settings_view,
};
use unbound_theme::Token;

struct AccentExpanderTestApp {
    locale: Locale,
}

struct AccentExpanderState {
    settings: SettingsStore,
    view: SettingsViewState,
    registry: SettingsRegistry,
}

impl Application for AccentExpanderTestApp {
    type State = AccentExpanderState;

    fn init(&mut self, _: &mut AppContext) -> Self::State {
        let mut view = SettingsViewState::default();
        view.active_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance);
        if view.is_section_expanded("appearance.accent") {
            view.toggle_section("appearance.accent");
        }
        AccentExpanderState {
            settings: SettingsStore::new(),
            view,
            registry: SettingsRegistry::with_default_modules(),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _: &mut AppContext,
    ) -> EventOutcome {
        let mut dirty = DirtyFlags::NONE;
        match event {
            AppEvent::Resize { .. } => {
                dirty = DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT);
            }
            AppEvent::Click { node, .. } => {
                if let Some(ev) = SettingsActionDecoder::decode(
                    node,
                    &state.settings,
                    &mut state.view,
                    &state.registry,
                ) {
                    apply_event(&mut state.settings, &mut state.view, &ev);
                }
                dirty = DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT);
            }
            _ => {}
        }
        EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let cfg = SettingsViewConfig::new(self.locale);
        let mut vs = state.view.clone();
        let mut hooks = NoopSettingsHooks;
        render_settings_view(
            ui,
            0x1953_0001,
            &cfg,
            &state.settings,
            &mut vs,
            &state.registry,
            &mut hooks,
        );
    }
}

fn has_header_fill_token(
    rt: &AppRuntime<AccentExpanderTestApp>,
    header: Rect,
    token: Token,
) -> bool {
    let raw = u32::from(token.raw());
    rt.host_primitives().iter().any(|p| {
        p.fill_token_or_uv == raw
            && (p.size[0] - header.size.x).abs() < 1.5
            && (p.size[1] - header.size.y).abs() < 1.5
    })
}

#[test]
fn expanded_accent_expander_header_multipoint_press_emits_card_bg_pressed_and_isolates_select() {
    let mut rt = AppRuntime::new(
        AccentExpanderTestApp {
            locale: Locale::EnUs,
        },
        Vec2::new(1280.0, 960.0),
    );
    rt.set_motion_policy(MotionPolicy::normal());
    let _ = rt.frame(1.0 / 60.0);

    let collapsed_header = rt
        .widget_rect(SETTINGS_EXPANDER_ACCENT_KEY)
        .expect("accent expander header rect before expand");
    let click_pt = Vec2::new(
        collapsed_header.origin.x + 120.0,
        collapsed_header.center().y,
    );
    let _ = rt.pointer_move(click_pt);
    let _ = rt.pointer_down(click_pt, PointerButton::Left);
    let _ = rt.pointer_up(click_pt, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);

    for _ in 0..20 {
        let _ = rt.tick(0.02);
        let _ = rt.frame(0.02);
    }

    assert!(
        rt.state().view.is_section_expanded("appearance.accent"),
        "clicking Accent color header must expand appearance.accent section"
    );

    let header = rt
        .widget_rect(SETTINGS_EXPANDER_ACCENT_KEY)
        .expect("accent expander header rect after expand");
    let select_rect = rt
        .widget_rect(SETTINGS_SELECT_ACCENT_MODE_KEY)
        .expect("accent mode select rect inside header");

    let probes = [
        (
            "left_icon_area",
            Vec2::new(header.origin.x + 24.0, header.center().y),
        ),
        (
            "middle_title_area",
            Vec2::new(header.origin.x + header.size.x * 0.35, header.center().y),
        ),
        (
            "right_chevron_area",
            Vec2::new(header.max().x - 20.0, header.center().y),
        ),
    ];

    for (label, pt) in probes {
        assert!(
            !select_rect.contains_point(pt),
            "probe {label} must not overlap inline Select"
        );

        let _ = rt.pointer_move(pt);
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            has_header_fill_token(&rt, header, Token::CARD_BG_HOVER),
            "expanded header hover at {label} must emit CARD_BG_HOVER"
        );

        let _ = rt.pointer_down(pt, PointerButton::Left);
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            has_header_fill_token(&rt, header, Token::CARD_BG_PRESSED),
            "expanded header press at {label} must emit CARD_BG_PRESSED"
        );

        let outside = Vec2::new(4.0, 4.0);
        let _ = rt.pointer_move(outside);
        let _ = rt.pointer_up(outside, PointerButton::Left);
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            rt.state().view.is_section_expanded("appearance.accent"),
            "dragging outside before release must keep expander open"
        );
    }

    let select_center = select_rect.center();
    let _ = rt.pointer_move(select_center);
    let _ = rt.pointer_down(select_center, PointerButton::Left);
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !has_header_fill_token(&rt, header, Token::CARD_BG_PRESSED),
        "pressing inline Select inside expanded header must not trigger header CARD_BG_PRESSED"
    );
}
