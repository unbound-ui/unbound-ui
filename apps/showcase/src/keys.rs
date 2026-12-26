use unbound_platform::PlatformKey;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    ToggleTheme,
    FocusButton,
    ClearFocus,
    Activate,
}

#[must_use]
pub fn resolve(key: &PlatformKey, button_focused: bool) -> Option<KeyAction> {
    match key {
        PlatformKey::Character(text) if text.eq_ignore_ascii_case("t") => {
            Some(KeyAction::ToggleTheme)
        }
        PlatformKey::Named(name) if name.eq_ignore_ascii_case("tab") => {
            Some(KeyAction::FocusButton)
        }
        PlatformKey::Named(name) if name.eq_ignore_ascii_case("escape") => {
            Some(KeyAction::ClearFocus)
        }
        PlatformKey::Named(name) if name.eq_ignore_ascii_case("enter") => {
            button_focused.then_some(KeyAction::Activate)
        }
        PlatformKey::Named(name) if name.eq_ignore_ascii_case("space") => Some(if button_focused {
            KeyAction::Activate
        } else {
            KeyAction::ToggleTheme
        }),
        _ => None,
    }
}
