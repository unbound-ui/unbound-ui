#![forbid(unsafe_op_in_unsafe_fn)]

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum KeyName {
    Char(char),
    Named(&'static str),
    Function(u8),
}

impl KeyName {
    #[must_use]
    pub const fn normalized(self) -> Self {
        match self {
            Self::Char(ch) => Self::Char(ch.to_ascii_lowercase()),
            Self::Named(name) => Self::Named(name),
            Self::Function(num) => Self::Function(num),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeyChord {
    pub key: KeyName,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

impl KeyChord {
    #[must_use]
    pub const fn new(key: KeyName) -> Self {
        Self {
            key,
            ctrl: false,
            shift: false,
            alt: false,
            meta: false,
        }
    }

    #[must_use]
    pub const fn character(character: char) -> Self {
        Self::new(KeyName::Char(character))
    }

    #[must_use]
    pub const fn named(name: &'static str) -> Self {
        Self::new(KeyName::Named(name))
    }

    #[must_use]
    pub const fn with_ctrl(mut self) -> Self {
        self.ctrl = true;
        self
    }

    #[must_use]
    pub const fn with_shift(mut self) -> Self {
        self.shift = true;
        self
    }

    #[must_use]
    pub const fn with_alt(mut self) -> Self {
        self.alt = true;
        self
    }

    #[must_use]
    pub const fn with_meta(mut self) -> Self {
        self.meta = true;
        self
    }

    #[must_use]
    pub const fn normalized(self) -> Self {
        Self {
            key: self.key.normalized(),
            ctrl: self.ctrl,
            shift: self.shift,
            alt: self.alt,
            meta: self.meta,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct KeyBinding {
    pub chord: KeyChord,
    pub prefix: Option<KeyChord>,
    pub context: Option<&'static str>,
    pub action: u64,
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct PendingSequence {
    prefix: KeyChord,
    started: f64,
}

#[derive(Debug)]
pub struct Keymap {
    bindings: Vec<KeyBinding>,
    pending: Option<PendingSequence>,
    sequence_window: f64,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::new()
    }
}

impl Keymap {
    pub const DEFAULT_SEQUENCE_WINDOW: f64 = 1.0;

    #[must_use]
    pub fn new() -> Self {
        Self {
            bindings: Vec::new(),
            pending: None,
            sequence_window: Self::DEFAULT_SEQUENCE_WINDOW,
        }
    }

    #[must_use]
    pub fn with_sequence_window(mut self, seconds: f64) -> Self {
        self.sequence_window = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            Self::DEFAULT_SEQUENCE_WINDOW
        };
        self
    }

    pub fn bind(&mut self, chord: KeyChord, context: Option<&'static str>, action: u64) {
        self.bindings.push(KeyBinding {
            chord,
            prefix: None,
            context,
            action,
        });
    }

    pub fn bind_sequence(
        &mut self,
        prefix: KeyChord,
        chord: KeyChord,
        context: Option<&'static str>,
        action: u64,
    ) {
        self.bindings.push(KeyBinding {
            chord,
            prefix: Some(prefix),
            context,
            action,
        });
    }

    #[must_use]
    pub fn bindings(&self) -> &[KeyBinding] {
        &self.bindings
    }

    #[must_use]
    pub fn pending(&self) -> Option<KeyChord> {
        self.pending.map(|pending| pending.prefix)
    }

    pub fn clear_pending(&mut self) {
        self.pending = None;
    }

    pub fn feed(&mut self, chord: KeyChord, context: Option<&str>, now: f64) -> Option<u64> {
        let norm_chord = chord.normalized();
        if let Some(pending) = self.pending.take() {
            let dt = now - pending.started;
            if dt.is_finite() && dt >= 0.0 && dt <= self.sequence_window {
                if let Some(action) = self.match_sequence(pending.prefix, norm_chord, context) {
                    return Some(action);
                }
            }
        }

        if let Some(action) = self.match_single(norm_chord, context) {
            return Some(action);
        }

        if now.is_finite() {
            let arms_sequence = self.bindings.iter().any(|binding| {
                binding.prefix.map(KeyChord::normalized) == Some(norm_chord)
                    && Self::context_matches(binding.context, context)
            });
            if arms_sequence {
                self.pending = Some(PendingSequence {
                    prefix: norm_chord,
                    started: now,
                });
            }
        }
        None
    }

    fn match_sequence(
        &self,
        prefix: KeyChord,
        chord: KeyChord,
        context: Option<&str>,
    ) -> Option<u64> {
        let norm_prefix = prefix.normalized();
        let norm_chord = chord.normalized();
        let mut global_fallback = None;
        for binding in self.bindings.iter().rev() {
            if binding.prefix.map(KeyChord::normalized) != Some(norm_prefix)
                || binding.chord.normalized() != norm_chord
            {
                continue;
            }
            match binding.context {
                Some(_) if Self::context_matches(binding.context, context) => {
                    return Some(binding.action);
                }
                None if global_fallback.is_none() => {
                    global_fallback = Some(binding.action);
                }
                _ => {}
            }
        }
        global_fallback
    }

    fn match_single(&self, chord: KeyChord, context: Option<&str>) -> Option<u64> {
        let norm_chord = chord.normalized();
        let mut global_fallback = None;
        for binding in self.bindings.iter().rev() {
            if binding.prefix.is_some() || binding.chord.normalized() != norm_chord {
                continue;
            }
            match binding.context {
                Some(_) if Self::context_matches(binding.context, context) => {
                    return Some(binding.action);
                }
                None if global_fallback.is_none() => {
                    global_fallback = Some(binding.action);
                }
                _ => {}
            }
        }
        global_fallback
    }

    fn context_matches(binding: Option<&'static str>, active: Option<&str>) -> bool {
        match (binding, active) {
            (None, _) => true,
            (Some(binding), Some(active)) => binding == active,
            (Some(_), None) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctrl_shift_p() -> KeyChord {
        KeyChord::character('p').with_ctrl().with_shift()
    }

    #[test]
    fn a_single_chord_fires_its_action() {
        let mut keymap = Keymap::new();
        keymap.bind(ctrl_shift_p(), None, 7);
        assert_eq!(keymap.feed(ctrl_shift_p(), None, 0.0), Some(7));
    }

    #[test]
    fn a_chord_with_the_wrong_modifiers_does_not_match() {
        let mut keymap = Keymap::new();
        keymap.bind(ctrl_shift_p(), None, 7);
        assert_eq!(
            keymap.feed(KeyChord::character('p').with_ctrl(), None, 0.0),
            None
        );
    }

    #[test]
    fn a_two_chord_sequence_fires_on_the_second_chord() {
        let mut keymap = Keymap::new();
        let prefix = KeyChord::character('k').with_ctrl();
        let chord = KeyChord::character('s').with_ctrl();
        keymap.bind_sequence(prefix, chord, None, 42);
        assert_eq!(keymap.feed(prefix, None, 0.0), None);
        assert_eq!(keymap.pending(), Some(prefix));
        assert_eq!(keymap.feed(chord, None, 0.2), Some(42));
        assert_eq!(keymap.pending(), None);
    }

    #[test]
    fn an_expired_prefix_does_not_fire_the_sequence() {
        let mut keymap = Keymap::new();
        let prefix = KeyChord::character('k').with_ctrl();
        let chord = KeyChord::character('s').with_ctrl();
        keymap.bind_sequence(prefix, chord, None, 42);
        assert_eq!(keymap.feed(prefix, None, 0.0), None);
        assert_eq!(keymap.feed(chord, None, 5.0), None);
    }

    #[test]
    fn an_exact_context_binding_wins_over_the_global_one() {
        let mut keymap = Keymap::new();
        keymap.bind(KeyChord::named("Escape"), None, 1);
        keymap.bind(KeyChord::named("Escape"), Some("Modal"), 2);
        assert_eq!(keymap.feed(KeyChord::named("Escape"), None, 0.0), Some(1));
        assert_eq!(
            keymap.feed(KeyChord::named("Escape"), Some("Modal"), 0.0),
            Some(2)
        );
        assert_eq!(
            keymap.feed(KeyChord::named("Escape"), Some("Canvas"), 0.0),
            Some(1),
            "an unrelated scope falls back to the global binding"
        );
    }

    #[test]
    fn a_scoped_sequence_needs_its_scope_to_arm() {
        let mut keymap = Keymap::new();
        let prefix = KeyChord::character('k').with_ctrl();
        let chord = KeyChord::character('s').with_ctrl();
        keymap.bind_sequence(prefix, chord, Some("Canvas"), 42);
        assert_eq!(keymap.feed(prefix, Some("TextInput"), 0.0), None);
        assert_eq!(keymap.pending(), None);
    }

    #[test]
    fn the_last_registered_binding_wins_inside_a_scope() {
        let mut keymap = Keymap::new();
        keymap.bind(ctrl_shift_p(), None, 1);
        keymap.bind(ctrl_shift_p(), None, 2);
        assert_eq!(keymap.feed(ctrl_shift_p(), None, 0.0), Some(2));
    }

    #[test]
    fn a_missed_sequence_lets_the_second_chord_act_on_its_own() {
        let mut keymap = Keymap::new();
        let prefix = KeyChord::character('k').with_ctrl();
        let other = KeyChord::character('x').with_ctrl();
        keymap.bind_sequence(prefix, KeyChord::character('s').with_ctrl(), None, 1);
        keymap.bind(other, None, 9);
        assert_eq!(keymap.feed(prefix, None, 0.0), None);
        assert_eq!(keymap.feed(other, None, 0.1), Some(9));
    }

    #[test]
    fn keymap_guards_non_finite_timestamps_and_clock_rollback() {
        let mut keymap = Keymap::new().with_sequence_window(f64::NAN);
        let prefix = KeyChord::character('k').with_ctrl();
        let chord = KeyChord::character('s').with_ctrl();
        keymap.bind_sequence(prefix, chord, None, 77);

        assert_eq!(keymap.feed(prefix, None, f64::NAN), None);
        assert_eq!(keymap.pending(), None);

        assert_eq!(keymap.feed(prefix, None, 5.0), None);
        assert_eq!(keymap.pending(), Some(prefix));
        assert_eq!(keymap.feed(chord, None, 4.9), None);
        assert_eq!(keymap.pending(), None);

        assert_eq!(keymap.feed(prefix, None, 5.0), None);
        assert_eq!(keymap.feed(chord, None, 5.5), Some(77));
    }
}
