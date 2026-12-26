use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::prelude::TextStyle;
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome,
    HostCapabilities, Modifiers, ViewBuilder,
};
use unbound_input::{CommandId, FocusScope, PointerButton, ScopeId, builtin_commands};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{ButtonDesc, SelectableTextDesc, TextInputDesc};

const ROOT_KEY: u64 = 0x2915_0001;
const PLAIN_TEXT_KEY: u64 = 0x2915_0002;
const EDITABLE_INPUT_KEY: u64 = 0x2915_0003;
const SELECTABLE_TEXT_KEY: u64 = 0x2915_0004;
const LANDMARK_A_SCOPE: u64 = 0x2915_0010;
const LANDMARK_B_SCOPE: u64 = 0x2915_0011;
const LANDMARK_A_BTN: u64 = 0x2915_0012;
const LANDMARK_B_BTN: u64 = 0x2915_0013;

const PANEL_LEFT_KEY: u64 = 0x2915_0100;
const PANEL_PLAIN_TEXT_KEY: u64 = 0x2915_0101;
const PANEL_BUTTON_KEY: u64 = 0x2915_0102;
const VIEWPORT_SCOPE_KEY: u64 = 0x2915_0200;
const VIEWPORT_CONTAINER_KEY: u64 = 0x2915_0201;
const VIEWPORT_PLAIN_TEXT_KEY: u64 = 0x2915_0202;
const VIEWPORT_INPUT_KEY: u64 = 0x2915_0203;
const VIEWPORT_SELECTABLE_KEY: u64 = 0x2915_0204;

#[derive(Default)]
struct ArbiterTestState {
    received_keys: Vec<(AppKey, Modifiers)>,
    received_commands: Vec<CommandId>,
    received_wheels: u32,
    input_value: String,
    viewport_input_value: String,
}

struct BareSurfaceTestApp;

impl Application for BareSurfaceTestApp {
    type State = ArbiterTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ArbiterTestState {
            input_value: "hello editable".to_owned(),
            ..Default::default()
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Key {
                key,
                pressed: true,
                modifiers,
            } => {
                state.received_keys.push((key, modifiers));
                EventOutcome::default()
            }
            AppEvent::Command { id, .. } => {
                state.received_commands.push(id);
                EventOutcome::default()
            }
            AppEvent::Wheel { .. } => {
                state.received_wheels += 1;
                EventOutcome::default()
            }
            _ => EventOutcome::default(),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.container(
            ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .gap(12.0)
                .width(Dim::px(600.0))
                .height(Dim::px(480.0)),
            move |root| {
                root.text(PLAIN_TEXT_KEY, "Read-only HUD label", TextStyle::default());
                root.text_input(
                    EDITABLE_INPUT_KEY,
                    TextInputDesc::new(Rect::new(0.0, 0.0, 320.0, 36.0))
                        .with_value(state.input_value.clone()),
                );
                root.selectable_text(
                    SELECTABLE_TEXT_KEY,
                    SelectableTextDesc::new(
                        Rect::new(0.0, 0.0, 320.0, 40.0),
                        "Selectable status text",
                    ),
                );
                root.focus_scope(
                    FocusScope::new(ScopeId::from_raw(LANDMARK_A_SCOPE)).with_landmark(true),
                    |s| {
                        s.button(
                            LANDMARK_A_BTN,
                            ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Region A"),
                        );
                    },
                );
                root.focus_scope(
                    FocusScope::new(ScopeId::from_raw(LANDMARK_B_SCOPE)).with_landmark(true),
                    |s| {
                        s.button(
                            LANDMARK_B_BTN,
                            ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Region B"),
                        );
                    },
                );
            },
        );
    }
}

struct MixedDesktopPassthroughApp;

impl Application for MixedDesktopPassthroughApp {
    type State = ArbiterTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ArbiterTestState {
            viewport_input_value: "inner editable".to_owned(),
            ..Default::default()
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Key {
                key,
                pressed: true,
                modifiers,
            } => {
                state.received_keys.push((key, modifiers));
                EventOutcome::default()
            }
            AppEvent::Command { id, .. } => {
                state.received_commands.push(id);
                EventOutcome::stopping(DirtyFlags::NONE)
            }
            AppEvent::Wheel { .. } => {
                state.received_wheels += 1;
                EventOutcome::default()
            }
            _ => EventOutcome::default(),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.container(
            ROOT_KEY,
            RawNodeDesc::container()
                .row()
                .gap(20.0)
                .width(Dim::px(860.0))
                .height(Dim::px(500.0)),
            move |root| {
                root.focus_scope(
                    FocusScope::new(ScopeId::from_raw(LANDMARK_A_SCOPE)).with_landmark(true),
                    |panel| {
                        panel.container(
                            PANEL_LEFT_KEY,
                            RawNodeDesc::container()
                                .column()
                                .gap(12.0)
                                .width(Dim::px(380.0))
                                .height(Dim::px(480.0)),
                            |col| {
                                col.text(
                                    PANEL_PLAIN_TEXT_KEY,
                                    "Editor panel plain text",
                                    TextStyle::default(),
                                );
                                col.button(
                                    PANEL_BUTTON_KEY,
                                    ButtonDesc::new(Rect::new(0.0, 0.0, 160.0, 36.0), "Panel Btn"),
                                );
                            },
                        );
                    },
                );

                root.input_passthrough_scope(ScopeId::from_raw(VIEWPORT_SCOPE_KEY), |vp| {
                    vp.container(
                        VIEWPORT_CONTAINER_KEY,
                        RawNodeDesc::container()
                            .column()
                            .gap(12.0)
                            .width(Dim::px(420.0))
                            .height(Dim::px(480.0)),
                        |col| {
                            col.text(
                                VIEWPORT_PLAIN_TEXT_KEY,
                                "Viewport overlay plain text",
                                TextStyle::default(),
                            );
                            col.text_input(
                                VIEWPORT_INPUT_KEY,
                                TextInputDesc::new(Rect::new(0.0, 0.0, 300.0, 36.0))
                                    .with_value(state.viewport_input_value.clone()),
                            );
                            col.selectable_text(
                                VIEWPORT_SELECTABLE_KEY,
                                SelectableTextDesc::new(
                                    Rect::new(0.0, 0.0, 300.0, 40.0),
                                    "Viewport selectable copy text",
                                ),
                            );
                        },
                    );
                });
            },
        );
    }
}

fn click_at<A: Application>(rt: &mut AppRuntime<A>, pos: Vec2, button: PointerButton) {
    rt.pointer_move(pos);
    rt.pointer_down(pos, button);
    rt.pointer_up(pos, button);
    let _ = rt.frame(0.016);
}

#[test]
fn bare_surface_blocks_plain_text_right_click_but_preserves_editable_and_selectable() {
    let mut rt = AppRuntime::with_host_capabilities(
        BareSurfaceTestApp,
        Vec2::new(640.0, 520.0),
        HostCapabilities::bare_surface(),
    );
    let _ = rt.frame(0.016);

    let plain_rect = rt.widget_rect(PLAIN_TEXT_KEY).expect("plain text rect");
    click_at(&mut rt, plain_rect.center(), PointerButton::Right);
    assert!(
        rt.builtin_text_context_menu_item_rect(0).is_none(),
        "BareSurface plain read-only text must not open built-in copy fallback menu"
    );

    let input_rect = rt.widget_rect(EDITABLE_INPUT_KEY).expect("text input rect");
    click_at(&mut rt, input_rect.center(), PointerButton::Right);
    let select_all_rect = rt
        .builtin_text_context_menu_item_rect(3)
        .expect("BareSurface editable input must retain Cut/Copy/Paste/Select All menu");
    click_at(&mut rt, select_all_rect.center(), PointerButton::Left);

    rt.context_mut().clipboard_set("");
    click_at(&mut rt, input_rect.center(), PointerButton::Right);
    let copy_rect = rt
        .builtin_text_context_menu_item_rect(1)
        .expect("Copy item should be at index 1 in Editable menu");
    click_at(&mut rt, copy_rect.center(), PointerButton::Left);
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some("hello editable")
    );

    let selectable_rect = rt
        .widget_rect(SELECTABLE_TEXT_KEY)
        .expect("selectable text rect");
    click_at(&mut rt, selectable_rect.center(), PointerButton::Right);
    assert!(
        rt.builtin_text_context_menu_item_rect(0).is_some(),
        "BareSurface opt-in selectable text must retain Copy item"
    );
    assert!(
        rt.builtin_text_context_menu_item_rect(1).is_some(),
        "BareSurface opt-in selectable text must retain Select All item"
    );
    assert!(
        rt.builtin_text_context_menu_item_rect(2).is_none(),
        "BareSurface opt-in selectable text must not append system DevTools items"
    );
}

#[test]
fn bare_surface_disables_scale_osd_and_desktop_commands_and_passes_through_unfocused_input() {
    let mut rt = AppRuntime::with_host_capabilities(
        BareSurfaceTestApp,
        Vec2::new(640.0, 520.0),
        HostCapabilities::bare_surface(),
    );
    let _ = rt.frame(0.016);

    assert!(!rt.context().scale_osd_config().enabled);
    assert!(!rt.context().scale_osd_config().ctrl_wheel_zoom);
    assert!(!rt.dock_drop_enabled());
    assert!(!rt.runtime_accepts_dock_drop());
    assert!(rt.active_managed_external_drag_hud_spec().is_none());

    let rt_dock = AppRuntime::with_host_capabilities(
        BareSurfaceTestApp,
        Vec2::new(640.0, 520.0),
        HostCapabilities::bare_surface().with_cross_window_docking(true),
    );
    assert!(rt_dock.dock_drop_enabled());
    assert!(rt_dock.runtime_accepts_dock_drop());

    let ctrl_mods = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    rt.set_modifiers(ctrl_mods);
    let (_, wheel_consumed) = rt.wheel_consumed(Vec2::new(500.0, 400.0), Vec2::new(0.0, 1.0));
    assert!(
        !wheel_consumed,
        "BareSurface Ctrl+Wheel must not be consumed"
    );
    assert!((rt.context().ui_scale() - 1.0).abs() < f32::EPSILON);
    assert_eq!(rt.state().received_wheels, 1);
    rt.set_modifiers(Modifiers::default());

    let probes = [
        (AppKey::Character('='), ctrl_mods),
        (AppKey::Character('f'), ctrl_mods),
        (
            AppKey::Character('p'),
            Modifiers {
                ctrl: true,
                shift: true,
                ..Modifiers::default()
            },
        ),
        (AppKey::F(6), Modifiers::default()),
        (AppKey::Tab, Modifiers::default()),
    ];
    for (key, mods) in probes {
        let (_, consumed) = rt.key_with_repeat_consumed(key, true, mods, false);
        assert!(
            !consumed,
            "BareSurface unfocused key {key:?} ({mods:?}) must pass through"
        );
    }
    assert!(
        rt.state().received_commands.is_empty(),
        "BareSurface must not fire DesktopShell commands"
    );
    assert_eq!(rt.state().received_keys.len(), probes.len());
    assert!(rt.context().focused_raw().is_none());

    let input_rect = rt.widget_rect(EDITABLE_INPUT_KEY).expect("text input rect");
    click_at(&mut rt, input_rect.center(), PointerButton::Left);
    assert_eq!(rt.context().focused_raw(), Some(EDITABLE_INPUT_KEY));

    rt.context_mut().clipboard_set("");
    let (_, _) = rt.key_with_repeat_consumed(AppKey::Character('a'), true, ctrl_mods, false);
    let (_, _) = rt.key_with_repeat_consumed(AppKey::Character('c'), true, ctrl_mods, false);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some("hello editable")
    );
}

#[test]
fn desktop_app_local_input_passthrough_scope_isolates_viewport_from_outside_panels() {
    let mut rt = AppRuntime::new(MixedDesktopPassthroughApp, Vec2::new(880.0, 520.0));
    let _ = rt.frame(0.016);

    let panel_text_rect = rt
        .widget_rect(PANEL_PLAIN_TEXT_KEY)
        .expect("panel plain text rect");
    let panel_btn_rect = rt.widget_rect(PANEL_BUTTON_KEY).expect("panel button rect");
    let vp_text_rect = rt
        .widget_rect(VIEWPORT_PLAIN_TEXT_KEY)
        .expect("viewport plain text rect");
    let vp_input_rect = rt
        .widget_rect(VIEWPORT_INPUT_KEY)
        .expect("viewport input rect");
    let vp_selectable_rect = rt
        .widget_rect(VIEWPORT_SELECTABLE_KEY)
        .expect("viewport selectable rect");

    let ctrl_mods = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };

    click_at(&mut rt, panel_text_rect.center(), PointerButton::Right);
    assert!(
        rt.builtin_text_context_menu_item_rect(0).is_some(),
        "DesktopApp panel outside passthrough must keep plain-text copy context menu"
    );
    let _ = rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.016);

    rt.pointer_move(panel_btn_rect.center());
    rt.set_modifiers(ctrl_mods);
    let (_, panel_wheel_consumed) = rt.wheel_consumed(panel_btn_rect.center(), Vec2::new(0.0, 1.0));
    assert!(panel_wheel_consumed);
    assert!(rt.context().ui_scale() > 1.0);
    rt.context_mut().set_ui_scale(1.0);
    rt.set_modifiers(Modifiers::default());
    let _ = rt.frame(0.016);

    let ctrl_shift_mods = Modifiers {
        ctrl: true,
        shift: true,
        ..Modifiers::default()
    };

    click_at(&mut rt, panel_btn_rect.center(), PointerButton::Left);
    rt.state_mut().received_commands.clear();
    let (_, palette_consumed) =
        rt.key_with_repeat_consumed(AppKey::Character('p'), true, ctrl_shift_mods, false);
    assert!(palette_consumed);
    assert_eq!(
        rt.state().received_commands,
        vec![CommandId::new(builtin_commands::PALETTE_TOGGLE)]
    );
    let (_, zoom_consumed) =
        rt.key_with_repeat_consumed(AppKey::Character('='), true, ctrl_mods, false);
    assert!(zoom_consumed);
    assert!(
        rt.state()
            .received_commands
            .contains(&CommandId::new(builtin_commands::VIEW_ZOOM_IN))
    );

    click_at(&mut rt, vp_text_rect.center(), PointerButton::Left);
    assert!(rt.context().focused_raw().is_none());

    click_at(&mut rt, vp_text_rect.center(), PointerButton::Right);
    assert!(
        rt.builtin_text_context_menu_item_rect(0).is_none(),
        "Plain read-only text inside input_passthrough_scope must block fallback context menu"
    );

    click_at(&mut rt, vp_input_rect.center(), PointerButton::Right);
    assert!(
        rt.builtin_text_context_menu_item_rect(3).is_some(),
        "Editable input inside input_passthrough_scope must keep Cut/Copy/Paste/Select All"
    );
    let _ = rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.016);

    click_at(&mut rt, vp_selectable_rect.center(), PointerButton::Right);
    assert!(
        rt.builtin_text_context_menu_item_rect(1).is_some(),
        "Selectable text inside input_passthrough_scope must keep Copy/Select All"
    );
    let _ = rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.016);

    click_at(&mut rt, vp_text_rect.center(), PointerButton::Left);
    rt.set_modifiers(ctrl_mods);
    let wheels_before = rt.state().received_wheels;
    let (_, vp_wheel_consumed) = rt.wheel_consumed(vp_text_rect.center(), Vec2::new(0.0, 1.0));
    assert!(
        !vp_wheel_consumed,
        "Ctrl+Wheel inside input_passthrough_scope must not trigger UI zoom"
    );
    assert!((rt.context().ui_scale() - 1.0).abs() < f32::EPSILON);
    assert_eq!(rt.state().received_wheels, wheels_before + 1);
    rt.set_modifiers(Modifiers::default());

    rt.state_mut().received_commands.clear();
    rt.state_mut().received_keys.clear();
    for (key, mods) in [
        (AppKey::Character('p'), ctrl_shift_mods),
        (AppKey::Character('='), ctrl_mods),
        (AppKey::F(6), Modifiers::default()),
        (AppKey::Tab, Modifiers::default()),
    ] {
        let (_, consumed) = rt.key_with_repeat_consumed(key, true, mods, false);
        assert!(
            !consumed,
            "Key {key:?} inside input_passthrough_scope must pass through"
        );
    }
    assert!(rt.state().received_commands.is_empty());
    assert!((rt.context().ui_scale() - 1.0).abs() < f32::EPSILON);
    assert_eq!(rt.state().received_keys.len(), 4);

    click_at(&mut rt, vp_input_rect.center(), PointerButton::Left);
    assert_eq!(rt.context().focused_raw(), Some(VIEWPORT_INPUT_KEY));
    rt.state_mut().received_commands.clear();
    rt.context_mut().clipboard_set("");
    let (_, _) = rt.key_with_repeat_consumed(AppKey::Character('a'), true, ctrl_mods, false);
    let (_, _) = rt.key_with_repeat_consumed(AppKey::Character('c'), true, ctrl_mods, false);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.context().clipboard_get().as_deref(),
        Some("inner editable")
    );
    let (_, _) = rt.key_with_repeat_consumed(AppKey::Character('p'), true, ctrl_shift_mods, false);
    assert!(
        !rt.state()
            .received_commands
            .contains(&CommandId::new(builtin_commands::PALETTE_TOGGLE)),
        "DesktopShell PALETTE_TOGGLE must remain blocked when focused inside input_passthrough_scope"
    );
}
