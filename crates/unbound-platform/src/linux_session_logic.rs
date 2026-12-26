use crate::window::SystemSessionEvent;

pub const LOGIN1_BUS_NAME: &str = "org.freedesktop.login1";
pub const LOGIN1_MANAGER_PATH: &str = "/org/freedesktop/login1";
pub const LOGIN1_MANAGER_IFACE: &str = "org.freedesktop.login1.Manager";
pub const LOGIN1_SESSION_IFACE: &str = "org.freedesktop.login1.Session";
pub const DBUS_PROPERTIES_IFACE: &str = "org.freedesktop.DBus.Properties";
pub const FREEDESKTOP_SCREENSAVER_IFACE: &str = "org.freedesktop.ScreenSaver";
pub const GNOME_SCREENSAVER_IFACE: &str = "org.gnome.ScreenSaver";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinuxSessionSignalPayload<'a> {
    Empty,
    Bool(bool),
    PropertiesChanged {
        changed_interface: &'a str,
        locked_hint: Option<bool>,
        active: Option<bool>,
    },
}

#[must_use]
pub const fn classify_login1_prepare_for_sleep(suspending: bool) -> SystemSessionEvent {
    if suspending {
        SystemSessionEvent::PowerSuspending
    } else {
        SystemSessionEvent::PowerResumed
    }
}

#[must_use]
pub fn classify_login1_session_signal(member: &str) -> Option<SystemSessionEvent> {
    match member {
        "Lock" => Some(SystemSessionEvent::SessionLocked),
        "Unlock" => Some(SystemSessionEvent::SessionUnlocked),
        _ => None,
    }
}

#[must_use]
pub fn classify_login1_session_property(property: &str, value: bool) -> Option<SystemSessionEvent> {
    match property {
        "LockedHint" => Some(if value {
            SystemSessionEvent::SessionLocked
        } else {
            SystemSessionEvent::SessionUnlocked
        }),
        "Active" => {
            if value {
                None
            } else {
                Some(SystemSessionEvent::SessionSwitched)
            }
        }
        _ => None,
    }
}

#[must_use]
pub fn classify_screensaver_active_changed(
    interface: &str,
    active: bool,
) -> Option<SystemSessionEvent> {
    match interface {
        FREEDESKTOP_SCREENSAVER_IFACE | GNOME_SCREENSAVER_IFACE => Some(if active {
            SystemSessionEvent::SessionLocked
        } else {
            SystemSessionEvent::SessionUnlocked
        }),
        _ => None,
    }
}

#[must_use]
pub fn classify_linux_session_signal(
    interface: &str,
    member: &str,
    payload: LinuxSessionSignalPayload<'_>,
) -> Vec<SystemSessionEvent> {
    match (interface, member, payload) {
        (LOGIN1_MANAGER_IFACE, "PrepareForSleep", LinuxSessionSignalPayload::Bool(suspending)) => {
            vec![classify_login1_prepare_for_sleep(suspending)]
        }
        (LOGIN1_SESSION_IFACE, member_name, LinuxSessionSignalPayload::Empty) => {
            classify_login1_session_signal(member_name)
                .into_iter()
                .collect()
        }
        (
            DBUS_PROPERTIES_IFACE,
            "PropertiesChanged",
            LinuxSessionSignalPayload::PropertiesChanged {
                changed_interface,
                locked_hint,
                active,
            },
        ) if changed_interface == LOGIN1_SESSION_IFACE => {
            let mut events = Vec::new();
            if let Some(locked) = locked_hint
                && let Some(ev) = classify_login1_session_property("LockedHint", locked)
            {
                events.push(ev);
            }
            if let Some(is_active) = active
                && let Some(ev) = classify_login1_session_property("Active", is_active)
            {
                events.push(ev);
            }
            events
        }
        (
            FREEDESKTOP_SCREENSAVER_IFACE | GNOME_SCREENSAVER_IFACE,
            "ActiveChanged",
            LinuxSessionSignalPayload::Bool(active),
        ) => classify_screensaver_active_changed(interface, active)
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinuxSessionEventTracker {
    locked: Option<bool>,
    suspending: Option<bool>,
}

impl LinuxSessionEventTracker {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            locked: None,
            suspending: None,
        }
    }

    #[must_use]
    pub fn accept(&mut self, event: SystemSessionEvent) -> Option<SystemSessionEvent> {
        match event {
            SystemSessionEvent::SessionLocked => {
                if self.locked == Some(true) {
                    None
                } else {
                    self.locked = Some(true);
                    Some(event)
                }
            }
            SystemSessionEvent::SessionUnlocked => {
                if self.locked == Some(false) {
                    None
                } else {
                    self.locked = Some(false);
                    Some(event)
                }
            }
            SystemSessionEvent::PowerSuspending => {
                if self.suspending == Some(true) {
                    None
                } else {
                    self.suspending = Some(true);
                    Some(event)
                }
            }
            SystemSessionEvent::PowerResumed => {
                if self.suspending == Some(false) {
                    None
                } else {
                    self.suspending = Some(false);
                    Some(event)
                }
            }
            SystemSessionEvent::SessionSwitched => Some(event),
        }
    }

    #[must_use]
    pub const fn is_locked(&self) -> Option<bool> {
        self.locked
    }

    #[must_use]
    pub const fn is_suspending(&self) -> Option<bool> {
        self.suspending
    }

    pub fn reset(&mut self) {
        self.locked = None;
        self.suspending = None;
    }
}

#[cfg(test)]
mod tests {
    use crate::linux_session_logic::{
        DBUS_PROPERTIES_IFACE, FREEDESKTOP_SCREENSAVER_IFACE, GNOME_SCREENSAVER_IFACE,
        LOGIN1_MANAGER_IFACE, LOGIN1_SESSION_IFACE, LinuxSessionEventTracker,
        LinuxSessionSignalPayload, classify_linux_session_signal,
        classify_login1_prepare_for_sleep, classify_login1_session_property,
        classify_login1_session_signal, classify_screensaver_active_changed,
    };
    use crate::window::SystemSessionEvent;

    #[test]
    fn classifies_login1_prepare_for_sleep() {
        assert_eq!(
            classify_login1_prepare_for_sleep(true),
            SystemSessionEvent::PowerSuspending
        );
        assert_eq!(
            classify_login1_prepare_for_sleep(false),
            SystemSessionEvent::PowerResumed
        );
        assert_eq!(
            classify_linux_session_signal(
                LOGIN1_MANAGER_IFACE,
                "PrepareForSleep",
                LinuxSessionSignalPayload::Bool(true),
            ),
            vec![SystemSessionEvent::PowerSuspending]
        );
        assert_eq!(
            classify_linux_session_signal(
                LOGIN1_MANAGER_IFACE,
                "PrepareForSleep",
                LinuxSessionSignalPayload::Bool(false),
            ),
            vec![SystemSessionEvent::PowerResumed]
        );
    }

    #[test]
    fn classifies_login1_session_lock_and_unlock() {
        assert_eq!(
            classify_login1_session_signal("Lock"),
            Some(SystemSessionEvent::SessionLocked)
        );
        assert_eq!(
            classify_login1_session_signal("Unlock"),
            Some(SystemSessionEvent::SessionUnlocked)
        );
        assert_eq!(classify_login1_session_signal("PauseDevice"), None);

        assert_eq!(
            classify_linux_session_signal(
                LOGIN1_SESSION_IFACE,
                "Lock",
                LinuxSessionSignalPayload::Empty,
            ),
            vec![SystemSessionEvent::SessionLocked]
        );
        assert_eq!(
            classify_linux_session_signal(
                LOGIN1_SESSION_IFACE,
                "Unlock",
                LinuxSessionSignalPayload::Empty,
            ),
            vec![SystemSessionEvent::SessionUnlocked]
        );
    }

    #[test]
    fn classifies_login1_properties_changed_locked_hint_and_active() {
        assert_eq!(
            classify_login1_session_property("LockedHint", true),
            Some(SystemSessionEvent::SessionLocked)
        );
        assert_eq!(
            classify_login1_session_property("LockedHint", false),
            Some(SystemSessionEvent::SessionUnlocked)
        );
        assert_eq!(
            classify_login1_session_property("Active", false),
            Some(SystemSessionEvent::SessionSwitched)
        );
        assert_eq!(classify_login1_session_property("Active", true), None);
        assert_eq!(classify_login1_session_property("IdleHint", true), None);

        assert_eq!(
            classify_linux_session_signal(
                DBUS_PROPERTIES_IFACE,
                "PropertiesChanged",
                LinuxSessionSignalPayload::PropertiesChanged {
                    changed_interface: LOGIN1_SESSION_IFACE,
                    locked_hint: Some(true),
                    active: Some(false),
                },
            ),
            vec![
                SystemSessionEvent::SessionLocked,
                SystemSessionEvent::SessionSwitched,
            ]
        );
        assert!(
            classify_linux_session_signal(
                DBUS_PROPERTIES_IFACE,
                "PropertiesChanged",
                LinuxSessionSignalPayload::PropertiesChanged {
                    changed_interface: LOGIN1_SESSION_IFACE,
                    locked_hint: None,
                    active: Some(true),
                },
            )
            .is_empty()
        );
        assert!(
            classify_linux_session_signal(
                DBUS_PROPERTIES_IFACE,
                "PropertiesChanged",
                LinuxSessionSignalPayload::PropertiesChanged {
                    changed_interface: LOGIN1_MANAGER_IFACE,
                    locked_hint: Some(true),
                    active: Some(false),
                },
            )
            .is_empty()
        );
    }

    #[test]
    fn classifies_freedesktop_and_gnome_screensaver_signals() {
        assert_eq!(
            classify_screensaver_active_changed(FREEDESKTOP_SCREENSAVER_IFACE, true),
            Some(SystemSessionEvent::SessionLocked)
        );
        assert_eq!(
            classify_screensaver_active_changed(FREEDESKTOP_SCREENSAVER_IFACE, false),
            Some(SystemSessionEvent::SessionUnlocked)
        );
        assert_eq!(
            classify_screensaver_active_changed(GNOME_SCREENSAVER_IFACE, true),
            Some(SystemSessionEvent::SessionLocked)
        );
        assert_eq!(
            classify_screensaver_active_changed(GNOME_SCREENSAVER_IFACE, false),
            Some(SystemSessionEvent::SessionUnlocked)
        );
        assert_eq!(
            classify_screensaver_active_changed("org.example.ScreenSaver", true),
            None
        );

        assert_eq!(
            classify_linux_session_signal(
                FREEDESKTOP_SCREENSAVER_IFACE,
                "ActiveChanged",
                LinuxSessionSignalPayload::Bool(true),
            ),
            vec![SystemSessionEvent::SessionLocked]
        );
        assert_eq!(
            classify_linux_session_signal(
                GNOME_SCREENSAVER_IFACE,
                "ActiveChanged",
                LinuxSessionSignalPayload::Bool(false),
            ),
            vec![SystemSessionEvent::SessionUnlocked]
        );
    }

    #[test]
    fn ignores_unknown_interfaces_members_and_mismatched_payloads() {
        assert!(
            classify_linux_session_signal(
                "org.example.Unknown",
                "PrepareForSleep",
                LinuxSessionSignalPayload::Bool(true),
            )
            .is_empty()
        );
        assert!(
            classify_linux_session_signal(
                LOGIN1_MANAGER_IFACE,
                "PrepareForShutdown",
                LinuxSessionSignalPayload::Bool(true),
            )
            .is_empty()
        );
        assert!(
            classify_linux_session_signal(
                LOGIN1_MANAGER_IFACE,
                "PrepareForSleep",
                LinuxSessionSignalPayload::Empty,
            )
            .is_empty()
        );
        assert!(
            classify_linux_session_signal(
                LOGIN1_SESSION_IFACE,
                "Lock",
                LinuxSessionSignalPayload::Bool(true),
            )
            .is_empty()
        );
        assert!(
            classify_linux_session_signal(
                GNOME_SCREENSAVER_IFACE,
                "ActiveChanged",
                LinuxSessionSignalPayload::Empty,
            )
            .is_empty()
        );
    }

    #[test]
    fn tracker_deduplicates_multi_source_bursts_and_allows_valid_transitions() {
        let mut tracker = LinuxSessionEventTracker::new();
        assert_eq!(tracker.is_locked(), None);
        assert_eq!(tracker.is_suspending(), None);

        assert_eq!(
            tracker.accept(SystemSessionEvent::SessionLocked),
            Some(SystemSessionEvent::SessionLocked)
        );
        assert_eq!(tracker.is_locked(), Some(true));
        assert_eq!(tracker.accept(SystemSessionEvent::SessionLocked), None);
        assert_eq!(tracker.accept(SystemSessionEvent::SessionLocked), None);

        assert_eq!(
            tracker.accept(SystemSessionEvent::SessionUnlocked),
            Some(SystemSessionEvent::SessionUnlocked)
        );
        assert_eq!(tracker.is_locked(), Some(false));
        assert_eq!(tracker.accept(SystemSessionEvent::SessionUnlocked), None);

        assert_eq!(
            tracker.accept(SystemSessionEvent::SessionLocked),
            Some(SystemSessionEvent::SessionLocked)
        );

        assert_eq!(
            tracker.accept(SystemSessionEvent::PowerSuspending),
            Some(SystemSessionEvent::PowerSuspending)
        );
        assert_eq!(tracker.is_suspending(), Some(true));
        assert_eq!(tracker.accept(SystemSessionEvent::PowerSuspending), None);
        assert_eq!(
            tracker.accept(SystemSessionEvent::PowerResumed),
            Some(SystemSessionEvent::PowerResumed)
        );
        assert_eq!(tracker.is_suspending(), Some(false));
        assert_eq!(tracker.accept(SystemSessionEvent::PowerResumed), None);
        assert_eq!(
            tracker.accept(SystemSessionEvent::PowerSuspending),
            Some(SystemSessionEvent::PowerSuspending)
        );

        assert_eq!(
            tracker.accept(SystemSessionEvent::SessionSwitched),
            Some(SystemSessionEvent::SessionSwitched)
        );
        assert_eq!(
            tracker.accept(SystemSessionEvent::SessionSwitched),
            Some(SystemSessionEvent::SessionSwitched)
        );
        assert_eq!(tracker.is_locked(), Some(true));
        assert_eq!(tracker.is_suspending(), Some(true));

        tracker.reset();
        assert_eq!(tracker.is_locked(), None);
        assert_eq!(tracker.is_suspending(), None);
    }
}
