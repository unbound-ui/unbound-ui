#![forbid(unsafe_op_in_unsafe_fn)]

use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ImeCompositionInterruptPolicy {
    #[default]
    Cancel,
    CommitPreedit,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ImePreedit {
    pub text: String,
    pub cursor: Option<(usize, usize)>,
}

impl ImePreedit {
    #[must_use]
    pub fn new(text: impl Into<String>, cursor: Option<(usize, usize)>) -> Self {
        let text = text.into();
        let cursor = cursor.map(|(a, b)| sanitize_cursor_range(&text, a, b));
        Self { text, cursor }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ImeCompositionPhase {
    #[default]
    Idle,
    Composing,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImeInputEvent {
    Start,
    Preedit {
        text: String,
        cursor: Option<(usize, usize)>,
    },
    Commit(String),
    Cancel,
    FocusChanged {
        new_target: Option<u64>,
        ime_allowed: bool,
    },
    WindowFocusChanged {
        active: bool,
    },
    Disabled,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImeCompositionAction {
    Noop,
    Started {
        target: Option<u64>,
    },
    Updated {
        target: Option<u64>,
        preedit: ImePreedit,
    },
    Committed {
        target: Option<u64>,
        text: String,
        forced: bool,
    },
    Cancelled {
        target: Option<u64>,
        discarded_text: String,
        forced: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImeCompositionState {
    phase: ImeCompositionPhase,
    active_target: Option<u64>,
    window_active: bool,
    ime_allowed: bool,
    preedit: Option<ImePreedit>,
    interrupt_policy: ImeCompositionInterruptPolicy,
}

impl Default for ImeCompositionState {
    fn default() -> Self {
        Self::new()
    }
}

impl ImeCompositionState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            phase: ImeCompositionPhase::Idle,
            active_target: None,
            window_active: true,
            ime_allowed: true,
            preedit: None,
            interrupt_policy: ImeCompositionInterruptPolicy::Cancel,
        }
    }

    #[must_use]
    pub const fn with_interrupt_policy(mut self, policy: ImeCompositionInterruptPolicy) -> Self {
        self.interrupt_policy = policy;
        self
    }

    pub fn set_interrupt_policy(&mut self, policy: ImeCompositionInterruptPolicy) {
        self.interrupt_policy = policy;
    }

    #[must_use]
    pub const fn interrupt_policy(&self) -> ImeCompositionInterruptPolicy {
        self.interrupt_policy
    }

    #[must_use]
    pub const fn phase(&self) -> ImeCompositionPhase {
        self.phase
    }

    #[must_use]
    pub const fn is_composing(&self) -> bool {
        matches!(self.phase, ImeCompositionPhase::Composing)
    }

    #[must_use]
    pub fn is_preedit_active(&self) -> bool {
        self.preedit.as_ref().is_some_and(|p| !p.text.is_empty())
    }

    #[must_use]
    pub fn preedit(&self) -> Option<&ImePreedit> {
        self.preedit.as_ref()
    }

    #[must_use]
    pub const fn active_target(&self) -> Option<u64> {
        self.active_target
    }

    #[must_use]
    pub const fn window_active(&self) -> bool {
        self.window_active
    }

    #[must_use]
    pub const fn ime_allowed(&self) -> bool {
        self.ime_allowed
    }

    pub fn reset(&mut self) {
        self.phase = ImeCompositionPhase::Idle;
        self.preedit = None;
    }

    pub fn apply(&mut self, event: ImeInputEvent) -> ImeCompositionAction {
        match event {
            ImeInputEvent::Start => self.handle_start(),
            ImeInputEvent::Preedit { text, cursor } => self.handle_preedit(text, cursor),
            ImeInputEvent::Commit(text) => self.handle_commit(text),
            ImeInputEvent::Cancel => self.handle_cancel(false),
            ImeInputEvent::FocusChanged {
                new_target,
                ime_allowed,
            } => self.handle_focus_changed(new_target, ime_allowed),
            ImeInputEvent::WindowFocusChanged { active } => {
                self.handle_window_focus_changed(active)
            }
            ImeInputEvent::Disabled => self.handle_disabled(),
        }
    }

    const fn can_accept_ime(&self) -> bool {
        self.window_active && self.ime_allowed
    }

    fn handle_start(&mut self) -> ImeCompositionAction {
        if !self.can_accept_ime() || self.is_composing() {
            return ImeCompositionAction::Noop;
        }
        self.phase = ImeCompositionPhase::Composing;
        self.preedit = None;
        ImeCompositionAction::Started {
            target: self.active_target,
        }
    }

    fn handle_preedit(
        &mut self,
        text: String,
        cursor: Option<(usize, usize)>,
    ) -> ImeCompositionAction {
        if text.is_empty() {
            if !self.is_composing() {
                self.preedit = None;
                return ImeCompositionAction::Noop;
            }
            return self.handle_cancel(false);
        }

        if !self.can_accept_ime() {
            self.phase = ImeCompositionPhase::Idle;
            self.preedit = None;
            return ImeCompositionAction::Noop;
        }

        let sanitized = ImePreedit::new(text, cursor);
        self.phase = ImeCompositionPhase::Composing;
        self.preedit = Some(sanitized.clone());
        ImeCompositionAction::Updated {
            target: self.active_target,
            preedit: sanitized,
        }
    }

    fn handle_commit(&mut self, text: String) -> ImeCompositionAction {
        let was_composing = self.is_composing();
        let discarded = self.preedit.take().map(|p| p.text).unwrap_or_default();
        self.phase = ImeCompositionPhase::Idle;

        if text.is_empty() {
            if was_composing {
                return ImeCompositionAction::Cancelled {
                    target: self.active_target,
                    discarded_text: discarded,
                    forced: false,
                };
            }
            return ImeCompositionAction::Noop;
        }

        if !self.can_accept_ime() && !was_composing {
            return ImeCompositionAction::Noop;
        }

        ImeCompositionAction::Committed {
            target: self.active_target,
            text,
            forced: false,
        }
    }

    fn handle_cancel(&mut self, forced: bool) -> ImeCompositionAction {
        if !self.is_composing() && self.preedit.is_none() {
            return ImeCompositionAction::Noop;
        }
        let discarded_text = self.preedit.take().map(|p| p.text).unwrap_or_default();
        self.phase = ImeCompositionPhase::Idle;
        ImeCompositionAction::Cancelled {
            target: self.active_target,
            discarded_text,
            forced,
        }
    }

    fn handle_focus_changed(
        &mut self,
        new_target: Option<u64>,
        ime_allowed: bool,
    ) -> ImeCompositionAction {
        let target_changed = new_target != self.active_target;
        let permission_revoked = !ime_allowed;

        let action = if (target_changed || permission_revoked) && self.is_composing() {
            self.interrupt_active_composition()
        } else {
            ImeCompositionAction::Noop
        };

        self.active_target = new_target;
        self.ime_allowed = ime_allowed;
        action
    }

    fn handle_window_focus_changed(&mut self, active: bool) -> ImeCompositionAction {
        self.window_active = active;
        if !active && self.is_composing() {
            return self.interrupt_active_composition();
        }
        ImeCompositionAction::Noop
    }

    fn handle_disabled(&mut self) -> ImeCompositionAction {
        self.ime_allowed = false;
        if self.is_composing() {
            return self.interrupt_active_composition();
        }
        self.preedit = None;
        ImeCompositionAction::Noop
    }

    fn interrupt_active_composition(&mut self) -> ImeCompositionAction {
        let old_target = self.active_target;
        let existing_text = self.preedit.take().map(|p| p.text).unwrap_or_default();
        self.phase = ImeCompositionPhase::Idle;

        match self.interrupt_policy {
            ImeCompositionInterruptPolicy::Cancel => ImeCompositionAction::Cancelled {
                target: old_target,
                discarded_text: existing_text,
                forced: true,
            },
            ImeCompositionInterruptPolicy::CommitPreedit => {
                if existing_text.is_empty() {
                    ImeCompositionAction::Cancelled {
                        target: old_target,
                        discarded_text: String::new(),
                        forced: true,
                    }
                } else {
                    ImeCompositionAction::Committed {
                        target: old_target,
                        text: existing_text,
                        forced: true,
                    }
                }
            }
        }
    }
}

fn sanitize_cursor_range(text: &str, a: usize, b: usize) -> (usize, usize) {
    let (raw_start, raw_end) = if a <= b { (a, b) } else { (b, a) };
    let start = floor_char_boundary_safe(text, raw_start.min(text.len()));
    let end = floor_char_boundary_safe(text, raw_end.min(text.len()));
    if start <= end {
        (start, end)
    } else {
        (end, start)
    }
}

fn floor_char_boundary_safe(text: &str, mut index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_update_commit_cancel_are_idempotent_and_safe() {
        let mut ime = ImeCompositionState::new();
        assert_eq!(ime.phase(), ImeCompositionPhase::Idle);
        assert!(!ime.is_composing());
        assert!(!ime.is_preedit_active());

        assert_eq!(ime.apply(ImeInputEvent::Cancel), ImeCompositionAction::Noop);
        assert_eq!(
            ime.apply(ImeInputEvent::Preedit {
                text: String::new(),
                cursor: Some((0, 0)),
            }),
            ImeCompositionAction::Noop
        );
        assert_eq!(
            ime.apply(ImeInputEvent::Commit(String::new())),
            ImeCompositionAction::Noop
        );
        assert!(!ime.is_composing());
        assert!(ime.preedit().is_none());

        assert_eq!(
            ime.apply(ImeInputEvent::Commit("\u{4F60}\u{597D}".to_owned())),
            ImeCompositionAction::Committed {
                target: None,
                text: "\u{4F60}\u{597D}".to_owned(),
                forced: false,
            }
        );
        assert!(!ime.is_composing());
        assert!(ime.preedit().is_none());
    }

    #[test]
    fn empty_preedit_clears_active_composition_without_dirty_state() {
        let mut ime = ImeCompositionState::new();
        ime.apply(ImeInputEvent::FocusChanged {
            new_target: Some(42),
            ime_allowed: true,
        });

        let updated = ime.apply(ImeInputEvent::Preedit {
            text: "zhong".to_owned(),
            cursor: Some((5, 5)),
        });
        assert!(matches!(updated, ImeCompositionAction::Updated { .. }));
        assert!(ime.is_composing());
        assert!(ime.is_preedit_active());

        let cleared = ime.apply(ImeInputEvent::Preedit {
            text: String::new(),
            cursor: None,
        });
        assert_eq!(
            cleared,
            ImeCompositionAction::Cancelled {
                target: Some(42),
                discarded_text: "zhong".to_owned(),
                forced: false,
            }
        );
        assert!(!ime.is_composing());
        assert!(!ime.is_preedit_active());
        assert!(ime.preedit().is_none());

        assert_eq!(
            ime.apply(ImeInputEvent::Preedit {
                text: String::new(),
                cursor: None,
            }),
            ImeCompositionAction::Noop
        );
    }

    #[test]
    fn focus_switch_and_window_blur_flush_composition_per_policy() {
        let mut cancel_ime = ImeCompositionState::new();
        cancel_ime.apply(ImeInputEvent::FocusChanged {
            new_target: Some(10),
            ime_allowed: true,
        });
        cancel_ime.apply(ImeInputEvent::Preedit {
            text: "nihao".to_owned(),
            cursor: Some((0, 5)),
        });
        let on_switch = cancel_ime.apply(ImeInputEvent::FocusChanged {
            new_target: Some(20),
            ime_allowed: true,
        });
        assert_eq!(
            on_switch,
            ImeCompositionAction::Cancelled {
                target: Some(10),
                discarded_text: "nihao".to_owned(),
                forced: true,
            }
        );
        assert!(!cancel_ime.is_composing());
        assert!(!cancel_ime.is_preedit_active());
        assert_eq!(cancel_ime.active_target(), Some(20));

        let mut commit_ime = ImeCompositionState::new()
            .with_interrupt_policy(ImeCompositionInterruptPolicy::CommitPreedit);
        commit_ime.apply(ImeInputEvent::FocusChanged {
            new_target: Some(77),
            ime_allowed: true,
        });
        commit_ime.apply(ImeInputEvent::Preedit {
            text: "\u{6D4B}\u{8BD5}".to_owned(),
            cursor: Some((99, 1)),
        });
        assert_eq!(
            commit_ime.preedit().and_then(|p| p.cursor),
            Some((0, "\u{6D4B}\u{8BD5}".len()))
        );
        let on_blur = commit_ime.apply(ImeInputEvent::WindowFocusChanged { active: false });
        assert_eq!(
            on_blur,
            ImeCompositionAction::Committed {
                target: Some(77),
                text: "\u{6D4B}\u{8BD5}".to_owned(),
                forced: true,
            }
        );
        assert!(!commit_ime.is_composing());
        assert!(commit_ime.preedit().is_none());

        assert_eq!(
            commit_ime.apply(ImeInputEvent::Preedit {
                text: "blocked".to_owned(),
                cursor: None,
            }),
            ImeCompositionAction::Noop
        );
        assert!(!commit_ime.is_composing());
    }
}
