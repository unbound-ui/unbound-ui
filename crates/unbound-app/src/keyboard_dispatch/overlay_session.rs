use unbound_input::{ActivationPolicy, DefaultActionPolicy};
use unbound_widgets::ContextKey;

use crate::{AppKey, Modifiers};

#[must_use]
pub const fn map_app_key_to_context_key(key: AppKey, modifiers: Modifiers) -> Option<ContextKey> {
    if modifiers.ctrl || modifiers.alt || modifiers.meta {
        return None;
    }
    match key {
        AppKey::Up if !modifiers.shift => Some(ContextKey::Up),
        AppKey::Down if !modifiers.shift => Some(ContextKey::Down),
        AppKey::Left if !modifiers.shift => Some(ContextKey::Left),
        AppKey::Right if !modifiers.shift => Some(ContextKey::Right),
        AppKey::Home if !modifiers.shift => Some(ContextKey::Home),
        AppKey::End if !modifiers.shift => Some(ContextKey::End),
        AppKey::Enter if !modifiers.shift => Some(ContextKey::Enter),
        AppKey::Space if !modifiers.shift => Some(ContextKey::Space),
        AppKey::Escape if !modifiers.shift => Some(ContextKey::Escape),
        AppKey::Character(ch) if !matches!(ch, '\u{0000}'..='\u{001f}' | '\u{007f}'..='\u{009f}' | ' ') => {
            Some(ContextKey::Char(ch))
        }
        _ => None,
    }
}

#[must_use]
pub const fn should_select_session_intercept(key: AppKey, modifiers: Modifiers) -> bool {
    if modifiers.ctrl || modifiers.alt || modifiers.meta || modifiers.shift {
        return false;
    }
    matches!(
        key,
        AppKey::Up
            | AppKey::Down
            | AppKey::Home
            | AppKey::End
            | AppKey::Enter
            | AppKey::Space
            | AppKey::Escape
    )
}

#[must_use]
pub const fn should_combobox_session_intercept(key: AppKey, modifiers: Modifiers) -> bool {
    if modifiers.ctrl || modifiers.alt || modifiers.meta || modifiers.shift {
        return false;
    }
    matches!(
        key,
        AppKey::Up | AppKey::Down | AppKey::Home | AppKey::End | AppKey::Enter | AppKey::Escape
    )
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DefaultActionDecision {
    Ignore,
    ConsumeSuppressed,
    Trigger(u64),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DefaultActionEvalInput {
    pub policy: DefaultActionPolicy,
    pub opened_frame_id: u64,
    pub current_frame_id: u64,
    pub key: AppKey,
    pub pressed: bool,
    pub modifiers: Modifiers,
    pub is_repeat: bool,
    pub enter_suppressed_until_release: bool,
    pub ime_preedit_active: bool,
    pub focused_activation_policy: ActivationPolicy,
    pub focused_is_multiline_text: bool,
}

#[must_use]
pub const fn evaluate_modal_default_action(input: DefaultActionEvalInput) -> DefaultActionDecision {
    if !input.pressed
        || !matches!(input.key, AppKey::Enter)
        || input.modifiers.ctrl
        || input.modifiers.alt
        || input.modifiers.meta
        || input.modifiers.shift
    {
        return DefaultActionDecision::Ignore;
    }

    let Some(target) = input.policy.target() else {
        return DefaultActionDecision::Ignore;
    };

    if input.ime_preedit_active || input.focused_is_multiline_text {
        return DefaultActionDecision::Ignore;
    }

    if matches!(
        input.focused_activation_policy,
        ActivationPolicy::Button | ActivationPolicy::Link
    ) {
        return DefaultActionDecision::Ignore;
    }

    if input.current_frame_id <= input.opened_frame_id
        || input.is_repeat
        || input.enter_suppressed_until_release
    {
        return DefaultActionDecision::ConsumeSuppressed;
    }

    DefaultActionDecision::Trigger(target)
}

#[cfg(test)]
mod tests {
    use unbound_input::{ActivationPolicy, DefaultActionPolicy};
    use unbound_widgets::ContextKey;

    use crate::keyboard_dispatch::overlay_session::{
        DefaultActionDecision, DefaultActionEvalInput, evaluate_modal_default_action,
        map_app_key_to_context_key, should_combobox_session_intercept,
        should_select_session_intercept,
    };
    use crate::{AppKey, Modifiers};

    #[test]
    fn context_key_mapping_covers_navigation_submenu_typeahead_and_filters_shortcuts() {
        let bare = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };

        assert_eq!(
            map_app_key_to_context_key(AppKey::Up, bare),
            Some(ContextKey::Up)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Down, bare),
            Some(ContextKey::Down)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Left, bare),
            Some(ContextKey::Left)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Right, bare),
            Some(ContextKey::Right)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Home, bare),
            Some(ContextKey::Home)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::End, bare),
            Some(ContextKey::End)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Enter, bare),
            Some(ContextKey::Enter)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Space, bare),
            Some(ContextKey::Space)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Escape, bare),
            Some(ContextKey::Escape)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Character('f'), bare),
            Some(ContextKey::Char('f'))
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Character('F'), shift),
            Some(ContextKey::Char('F'))
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Character('c'), ctrl),
            None
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Character(' '), bare),
            None
        );
    }

    #[test]
    fn combobox_intercepts_navigation_only_and_passes_text_keys_through() {
        let bare = Modifiers::default();
        for nav in [
            AppKey::Up,
            AppKey::Down,
            AppKey::Home,
            AppKey::End,
            AppKey::Enter,
            AppKey::Escape,
        ] {
            assert!(should_combobox_session_intercept(nav, bare));
            assert!(should_select_session_intercept(nav, bare));
        }
        for text_key in [
            AppKey::Character('a'),
            AppKey::Space,
            AppKey::Backspace,
            AppKey::Delete,
            AppKey::Left,
            AppKey::Right,
        ] {
            assert!(!should_combobox_session_intercept(text_key, bare));
        }
        assert!(should_select_session_intercept(AppKey::Space, bare));
    }

    #[test]
    fn default_action_enforces_first_frame_inertia_repeat_and_control_guards() {
        let base = DefaultActionEvalInput {
            policy: DefaultActionPolicy::Confirm(900),
            opened_frame_id: 10,
            current_frame_id: 11,
            key: AppKey::Enter,
            pressed: true,
            modifiers: Modifiers::default(),
            is_repeat: false,
            enter_suppressed_until_release: false,
            ime_preedit_active: false,
            focused_activation_policy: ActivationPolicy::Toggle,
            focused_is_multiline_text: false,
        };

        assert_eq!(
            evaluate_modal_default_action(base),
            DefaultActionDecision::Trigger(900)
        );

        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                current_frame_id: 10,
                ..base
            }),
            DefaultActionDecision::ConsumeSuppressed
        );

        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                is_repeat: true,
                ..base
            }),
            DefaultActionDecision::ConsumeSuppressed
        );
        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                enter_suppressed_until_release: true,
                ..base
            }),
            DefaultActionDecision::ConsumeSuppressed
        );

        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                focused_activation_policy: ActivationPolicy::Button,
                ..base
            }),
            DefaultActionDecision::Ignore
        );
        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                focused_activation_policy: ActivationPolicy::Link,
                ..base
            }),
            DefaultActionDecision::Ignore
        );
        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                focused_is_multiline_text: true,
                ..base
            }),
            DefaultActionDecision::Ignore
        );
        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                ime_preedit_active: true,
                ..base
            }),
            DefaultActionDecision::Ignore
        );

        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                policy: DefaultActionPolicy::CancelSafe(901),
                ..base
            }),
            DefaultActionDecision::Trigger(901)
        );
    }
}
