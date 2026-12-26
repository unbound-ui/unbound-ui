use unbound_input::ActivationPolicy;

use crate::{AppKey, Modifiers};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ActivationKey {
    Enter,
    Space,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PressedKeySession {
    pub node: u64,
    pub key: ActivationKey,
    pub policy: ActivationPolicy,
}

impl PressedKeySession {
    #[must_use]
    pub const fn suppresses_space_text(self) -> bool {
        matches!(self.key, ActivationKey::Space)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ActivationDecision {
    Ignore,
    ConsumeOnly,
    StartPressedSession(PressedKeySession),
    TriggerClick { node: u64, clear_session: bool },
    CancelSession,
}

#[must_use]
pub const fn evaluate_activation_key(
    policy: ActivationPolicy,
    focused_node: Option<u64>,
    key: AppKey,
    pressed: bool,
    modifiers: Modifiers,
    is_repeat: bool,
    session: Option<PressedKeySession>,
) -> ActivationDecision {
    if !pressed {
        if matches!(key, AppKey::Space) {
            if let Some(active) = session {
                if matches!(active.key, ActivationKey::Space) {
                    if let Some(cur) = focused_node {
                        if cur == active.node {
                            return ActivationDecision::TriggerClick {
                                node: active.node,
                                clear_session: true,
                            };
                        }
                    }
                    return ActivationDecision::CancelSession;
                }
            }
        }
        return ActivationDecision::Ignore;
    }

    if modifiers.ctrl || modifiers.alt || modifiers.meta || modifiers.shift {
        return ActivationDecision::Ignore;
    }

    let Some(node) = focused_node else {
        return ActivationDecision::Ignore;
    };

    match key {
        AppKey::Enter => match policy {
            ActivationPolicy::Button | ActivationPolicy::Link => {
                if is_repeat {
                    ActivationDecision::ConsumeOnly
                } else {
                    ActivationDecision::TriggerClick {
                        node,
                        clear_session: session.is_some(),
                    }
                }
            }
            ActivationPolicy::Toggle | ActivationPolicy::Custom | ActivationPolicy::None => {
                ActivationDecision::Ignore
            }
        },
        AppKey::Space => match policy {
            ActivationPolicy::Button | ActivationPolicy::Toggle => {
                if is_repeat {
                    ActivationDecision::ConsumeOnly
                } else {
                    ActivationDecision::StartPressedSession(PressedKeySession {
                        node,
                        key: ActivationKey::Space,
                        policy,
                    })
                }
            }
            ActivationPolicy::Link | ActivationPolicy::Custom | ActivationPolicy::None => {
                ActivationDecision::Ignore
            }
        },
        _ => ActivationDecision::Ignore,
    }
}

#[must_use]
pub fn should_suppress_space_text(session: Option<PressedKeySession>, text: &str) -> bool {
    matches!(session, Some(active) if active.suppresses_space_text()) && text == " "
}

#[cfg(test)]
mod tests {
    use unbound_input::ActivationPolicy;

    use crate::keyboard_dispatch::activation::{
        ActivationDecision, ActivationKey, PressedKeySession, evaluate_activation_key,
        should_suppress_space_text,
    };
    use crate::{AppKey, Modifiers};

    #[test]
    fn button_supports_enter_keydown_and_space_press_release_with_repeat_and_mod_guards() {
        let bare = Modifiers::default();
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };

        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(10),
                AppKey::Enter,
                true,
                bare,
                false,
                None,
            ),
            ActivationDecision::TriggerClick {
                node: 10,
                clear_session: false,
            }
        );

        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(10),
                AppKey::Enter,
                true,
                bare,
                true,
                None,
            ),
            ActivationDecision::ConsumeOnly
        );
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(10),
                AppKey::Enter,
                true,
                ctrl,
                false,
                None,
            ),
            ActivationDecision::Ignore
        );
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(10),
                AppKey::Enter,
                true,
                shift,
                false,
                None,
            ),
            ActivationDecision::Ignore
        );

        let expected_session = PressedKeySession {
            node: 10,
            key: ActivationKey::Space,
            policy: ActivationPolicy::Button,
        };
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(10),
                AppKey::Space,
                true,
                bare,
                false,
                None,
            ),
            ActivationDecision::StartPressedSession(expected_session)
        );
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(10),
                AppKey::Space,
                true,
                bare,
                true,
                Some(expected_session),
            ),
            ActivationDecision::ConsumeOnly
        );
        assert!(should_suppress_space_text(Some(expected_session), " "));
        assert!(!should_suppress_space_text(Some(expected_session), "a"));
        assert!(!should_suppress_space_text(None, " "));

        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(10),
                AppKey::Space,
                false,
                bare,
                false,
                Some(expected_session),
            ),
            ActivationDecision::TriggerClick {
                node: 10,
                clear_session: true,
            }
        );

        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(20),
                AppKey::Space,
                false,
                bare,
                false,
                Some(expected_session),
            ),
            ActivationDecision::CancelSession
        );
    }

    #[test]
    fn toggle_only_activates_on_space_release_and_passes_enter_through() {
        let bare = Modifiers::default();
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Toggle,
                Some(42),
                AppKey::Enter,
                true,
                bare,
                false,
                None,
            ),
            ActivationDecision::Ignore
        );

        let session = PressedKeySession {
            node: 42,
            key: ActivationKey::Space,
            policy: ActivationPolicy::Toggle,
        };
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Toggle,
                Some(42),
                AppKey::Space,
                true,
                bare,
                false,
                None,
            ),
            ActivationDecision::StartPressedSession(session)
        );
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Toggle,
                Some(42),
                AppKey::Space,
                false,
                bare,
                false,
                Some(session),
            ),
            ActivationDecision::TriggerClick {
                node: 42,
                clear_session: true,
            }
        );
    }

    #[test]
    fn link_only_activates_on_enter_and_custom_or_none_never_synthesize_click() {
        let bare = Modifiers::default();
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Link,
                Some(7),
                AppKey::Enter,
                true,
                bare,
                false,
                None,
            ),
            ActivationDecision::TriggerClick {
                node: 7,
                clear_session: false,
            }
        );
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Link,
                Some(7),
                AppKey::Space,
                true,
                bare,
                false,
                None,
            ),
            ActivationDecision::Ignore
        );

        for policy in [ActivationPolicy::Custom, ActivationPolicy::None] {
            for key in [AppKey::Enter, AppKey::Space] {
                assert_eq!(
                    evaluate_activation_key(policy, Some(9), key, true, bare, false, None),
                    ActivationDecision::Ignore
                );
            }
        }
    }
}
