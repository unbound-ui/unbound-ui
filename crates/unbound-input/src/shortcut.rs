#![forbid(unsafe_op_in_unsafe_fn)]

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use smallvec::{SmallVec, smallvec};
use unbound_math::Vec2;

use crate::keymap::{KeyChord, KeyName};
use crate::pointer::PointerButton;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModifierKey {
    Ctrl,
    Shift,
    Alt,
    Meta,
}

impl ModifierKey {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ctrl => "Ctrl",
            Self::Shift => "Shift",
            Self::Alt => "Alt",
            Self::Meta => "Meta",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
    Other(u16),
}

impl MouseButton {
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Left => "MouseLeft".to_owned(),
            Self::Right => "MouseRight".to_owned(),
            Self::Middle => "MouseMiddle".to_owned(),
            Self::X1 => "MouseX1".to_owned(),
            Self::X2 => "MouseX2".to_owned(),
            Self::Other(code) => format!("Mouse{code}"),
        }
    }
}

impl From<PointerButton> for MouseButton {
    fn from(button: PointerButton) -> Self {
        match button {
            PointerButton::Left => Self::Left,
            PointerButton::Right => Self::Right,
            PointerButton::Middle => Self::Middle,
            PointerButton::Back => Self::X1,
            PointerButton::Forward => Self::X2,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WheelDirection {
    Up,
    Down,
    Left,
    Right,
}

impl WheelDirection {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Up => "WheelUp",
            Self::Down => "WheelDown",
            Self::Left => "WheelLeft",
            Self::Right => "WheelRight",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum InputKey {
    Char(char),
    Named(&'static str),
    Function(u8),
    Modifier(ModifierKey),
    Mouse(MouseButton),
    Wheel(WheelDirection),
}

impl InputKey {
    #[must_use]
    pub const fn char(ch: char) -> Self {
        Self::Char(ch)
    }

    #[must_use]
    pub const fn named(name: &'static str) -> Self {
        Self::Named(name)
    }

    #[must_use]
    pub const fn function(num: u8) -> Self {
        Self::Function(num)
    }

    #[must_use]
    pub const fn modifier(modifier: ModifierKey) -> Self {
        Self::Modifier(modifier)
    }

    #[must_use]
    pub const fn mouse(button: MouseButton) -> Self {
        Self::Mouse(button)
    }

    #[must_use]
    pub const fn wheel(dir: WheelDirection) -> Self {
        Self::Wheel(dir)
    }

    #[must_use]
    pub fn is_escape(self) -> bool {
        matches!(self, Self::Named("Escape"))
    }

    #[must_use]
    pub const fn is_mouse_left(self) -> bool {
        matches!(self, Self::Mouse(MouseButton::Left))
    }

    #[must_use]
    pub const fn is_keyboard(self) -> bool {
        matches!(
            self,
            Self::Char(_) | Self::Named(_) | Self::Function(_) | Self::Modifier(_)
        )
    }

    #[must_use]
    pub const fn is_pointer_or_wheel(self) -> bool {
        matches!(self, Self::Mouse(_) | Self::Wheel(_))
    }

    #[must_use]
    pub const fn normalized(self) -> Self {
        match self {
            Self::Char(ch) => Self::Char(ch.to_ascii_lowercase()),
            other => other,
        }
    }

    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Char(ch) => ch.to_uppercase().to_string(),
            Self::Named(name) => name.to_owned(),
            Self::Function(num) => format!("F{num}"),
            Self::Modifier(m) => m.label().to_owned(),
            Self::Mouse(btn) => btn.label(),
            Self::Wheel(dir) => dir.label().to_owned(),
        }
    }
}

impl From<KeyName> for InputKey {
    fn from(name: KeyName) -> Self {
        match name {
            KeyName::Char(c) => Self::Char(c),
            KeyName::Named(s) => Self::Named(s),
            KeyName::Function(f) => Self::Function(f),
        }
    }
}

fn intern_named_key(s: &str) -> &'static str {
    match s {
        "Tab" => "Tab",
        "Escape" => "Escape",
        "Enter" => "Enter",
        "Space" => "Space",
        "Backspace" => "Backspace",
        "Delete" => "Delete",
        "Insert" => "Insert",
        "ArrowLeft" => "ArrowLeft",
        "ArrowRight" => "ArrowRight",
        "ArrowUp" => "ArrowUp",
        "ArrowDown" => "ArrowDown",
        "Home" => "Home",
        "End" => "End",
        "PageUp" => "PageUp",
        "PageDown" => "PageDown",
        "ContextMenu" => "ContextMenu",
        "CapsLock" => "CapsLock",
        "Copy" => "Copy",
        "Cut" => "Cut",
        "Paste" => "Paste",
        "Undo" => "Undo",
        "Redo" => "Redo",
        "PrintScreen" => "PrintScreen",
        "ScrollLock" => "ScrollLock",
        "Pause" => "Pause",
        "NumLock" => "NumLock",
        _ => Box::leak(s.to_owned().into_boxed_str()),
    }
}

impl Serialize for InputKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let repr = match self {
            Self::Char(c) => format!("Char:{c}"),
            Self::Named(s) => format!("Named:{s}"),
            Self::Function(n) => format!("Function:{n}"),
            Self::Modifier(m) => format!("Modifier:{}", m.label()),
            Self::Mouse(b) => match b {
                MouseButton::Left => "Mouse:Left".to_owned(),
                MouseButton::Right => "Mouse:Right".to_owned(),
                MouseButton::Middle => "Mouse:Middle".to_owned(),
                MouseButton::X1 => "Mouse:X1".to_owned(),
                MouseButton::X2 => "Mouse:X2".to_owned(),
                MouseButton::Other(n) => format!("Mouse:Other:{n}"),
            },
            Self::Wheel(w) => format!("Wheel:{}", w.label()),
        };
        serializer.serialize_str(&repr)
    }
}

impl<'de> Deserialize<'de> for InputKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        if let Some(rest) = s.strip_prefix("Char:") {
            let mut chars = rest.chars();
            let ch = chars
                .next()
                .ok_or_else(|| serde::de::Error::custom("empty Char key"))?;
            return Ok(Self::Char(ch));
        }
        if let Some(rest) = s.strip_prefix("Named:") {
            return Ok(Self::Named(intern_named_key(rest)));
        }
        if let Some(rest) = s.strip_prefix("Function:") {
            let num: u8 = rest
                .parse()
                .map_err(|_| serde::de::Error::custom("invalid Function key"))?;
            return Ok(Self::Function(num));
        }
        if let Some(rest) = s.strip_prefix("Modifier:") {
            return match rest {
                "Ctrl" => Ok(Self::Modifier(ModifierKey::Ctrl)),
                "Shift" => Ok(Self::Modifier(ModifierKey::Shift)),
                "Alt" => Ok(Self::Modifier(ModifierKey::Alt)),
                "Meta" => Ok(Self::Modifier(ModifierKey::Meta)),
                _ => Err(serde::de::Error::custom("invalid Modifier key")),
            };
        }
        if let Some(rest) = s.strip_prefix("Mouse:") {
            return match rest {
                "Left" => Ok(Self::Mouse(MouseButton::Left)),
                "Right" => Ok(Self::Mouse(MouseButton::Right)),
                "Middle" => Ok(Self::Mouse(MouseButton::Middle)),
                "X1" => Ok(Self::Mouse(MouseButton::X1)),
                "X2" => Ok(Self::Mouse(MouseButton::X2)),
                _ => {
                    if let Some(num_str) = rest.strip_prefix("Other:") {
                        let code: u16 = num_str
                            .parse()
                            .map_err(|_| serde::de::Error::custom("invalid Mouse:Other code"))?;
                        Ok(Self::Mouse(MouseButton::Other(code)))
                    } else {
                        Err(serde::de::Error::custom("invalid Mouse key"))
                    }
                }
            };
        }
        if let Some(rest) = s.strip_prefix("Wheel:") {
            return match rest {
                "WheelUp" | "Up" => Ok(Self::Wheel(WheelDirection::Up)),
                "WheelDown" | "Down" => Ok(Self::Wheel(WheelDirection::Down)),
                "WheelLeft" | "Left" => Ok(Self::Wheel(WheelDirection::Left)),
                "WheelRight" | "Right" => Ok(Self::Wheel(WheelDirection::Right)),
                _ => Err(serde::de::Error::custom("invalid Wheel key")),
            };
        }
        Err(serde::de::Error::custom("unrecognized InputKey format"))
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InputChord {
    pub key: InputKey,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

impl InputChord {
    #[must_use]
    pub const fn new(key: InputKey) -> Self {
        Self {
            key,
            ctrl: false,
            shift: false,
            alt: false,
            meta: false,
        }
    }

    #[must_use]
    pub const fn character(ch: char) -> Self {
        Self::new(InputKey::Char(ch))
    }

    #[must_use]
    pub const fn named(name: &'static str) -> Self {
        Self::new(InputKey::Named(name))
    }

    #[must_use]
    pub const fn function(num: u8) -> Self {
        Self::new(InputKey::Function(num))
    }

    #[must_use]
    pub const fn modifier(modifier: ModifierKey) -> Self {
        Self::new(InputKey::Modifier(modifier))
    }

    #[must_use]
    pub const fn mouse(button: MouseButton) -> Self {
        Self::new(InputKey::Mouse(button))
    }

    #[must_use]
    pub const fn wheel(dir: WheelDirection) -> Self {
        Self::new(InputKey::Wheel(dir))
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
    pub const fn has_no_modifiers(self) -> bool {
        !self.ctrl && !self.shift && !self.alt && !self.meta
    }

    #[must_use]
    pub const fn is_plain_or_shift_only(self) -> bool {
        !self.ctrl && !self.alt && !self.meta
    }

    #[must_use]
    pub const fn normalized(self) -> Self {
        let key = self.key.normalized();
        let (mut ctrl, mut shift, mut alt, mut meta) = (self.ctrl, self.shift, self.alt, self.meta);
        match key {
            InputKey::Modifier(ModifierKey::Ctrl) => ctrl = false,
            InputKey::Modifier(ModifierKey::Shift) => shift = false,
            InputKey::Modifier(ModifierKey::Alt) => alt = false,
            InputKey::Modifier(ModifierKey::Meta) => meta = false,
            _ => {}
        }
        Self {
            key,
            ctrl,
            shift,
            alt,
            meta,
        }
    }

    #[must_use]
    pub fn display_label(self) -> String {
        let mut parts: SmallVec<[String; 5]> = SmallVec::new();
        if self.ctrl {
            parts.push("Ctrl".to_owned());
        }
        if self.alt {
            parts.push("Alt".to_owned());
        }
        if self.shift {
            parts.push("Shift".to_owned());
        }
        if self.meta {
            parts.push("Meta".to_owned());
        }
        parts.push(self.key.label());
        parts.join("+")
    }
}

impl fmt::Display for InputChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display_label())
    }
}

impl From<KeyChord> for InputChord {
    fn from(chord: KeyChord) -> Self {
        Self {
            key: InputKey::from(chord.key),
            ctrl: chord.ctrl,
            shift: chord.shift,
            alt: chord.alt,
            meta: chord.meta,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct InputSequence(pub SmallVec<[InputChord; 4]>);

impl InputSequence {
    #[must_use]
    pub fn single(chord: InputChord) -> Self {
        Self(smallvec![chord])
    }

    #[must_use]
    pub fn from_chords(chords: impl IntoIterator<Item = InputChord>) -> Self {
        Self(chords.into_iter().collect())
    }

    #[must_use]
    pub fn steps(&self) -> &[InputChord] {
        &self.0
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[must_use]
    pub fn first(&self) -> Option<InputChord> {
        self.0.first().copied()
    }

    #[must_use]
    pub fn is_multi_step(&self) -> bool {
        self.0.len() > 1
    }

    #[must_use]
    pub fn normalized(&self) -> Self {
        Self(self.0.iter().copied().map(InputChord::normalized).collect())
    }

    #[must_use]
    pub fn display_label(&self) -> String {
        self.0
            .iter()
            .map(|c| c.display_label())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl From<InputChord> for InputSequence {
    fn from(chord: InputChord) -> Self {
        Self::single(chord)
    }
}

impl<const N: usize> From<[InputChord; N]> for InputSequence {
    fn from(chords: [InputChord; N]) -> Self {
        Self::from_chords(chords)
    }
}

impl From<Vec<InputChord>> for InputSequence {
    fn from(chords: Vec<InputChord>) -> Self {
        Self(SmallVec::from_vec(chords))
    }
}

impl fmt::Display for InputSequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display_label())
    }
}

impl Serialize for InputSequence {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.as_slice().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for InputSequence {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let vec = Vec::<InputChord>::deserialize(deserializer)?;
        Ok(Self(SmallVec::from_vec(vec)))
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DragDirection {
    #[default]
    Any,
    Horizontal,
    Vertical,
    Left,
    Right,
    Up,
    Down,
}

impl DragDirection {
    #[must_use]
    pub fn matches_delta(self, delta: Vec2) -> bool {
        match self {
            Self::Any => true,
            Self::Horizontal => delta.x.abs() >= delta.y.abs(),
            Self::Vertical => delta.y.abs() >= delta.x.abs(),
            Self::Left => delta.x < 0.0 && delta.x.abs() >= delta.y.abs(),
            Self::Right => delta.x > 0.0 && delta.x.abs() >= delta.y.abs(),
            Self::Up => delta.y < 0.0 && delta.y.abs() >= delta.x.abs(),
            Self::Down => delta.y > 0.0 && delta.y.abs() >= delta.x.abs(),
        }
    }

    #[must_use]
    pub const fn specificity(self) -> u8 {
        match self {
            Self::Left | Self::Right | Self::Up | Self::Down => 2,
            Self::Horizontal | Self::Vertical => 1,
            Self::Any => 0,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Any => "Any",
            Self::Horizontal => "Horizontal",
            Self::Vertical => "Vertical",
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Up => "Up",
            Self::Down => "Down",
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TriggerPhase {
    #[default]
    Press,
    PressRepeat,
    Release,
    Click,
    DoubleTap,
    Hold,
    Drag(DragDirection),
}

impl TriggerPhase {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Press => "Press",
            Self::PressRepeat => "PressRepeat",
            Self::Release => "Release",
            Self::Click => "Click",
            Self::DoubleTap => "DoubleTap",
            Self::Hold => "Hold",
            Self::Drag(_) => "Drag",
        }
    }

    #[must_use]
    pub fn conflicts_mutually_with(self, other: Self) -> bool {
        if self == other {
            return true;
        }
        matches!(
            (self, other),
            (Self::Press, Self::PressRepeat) | (Self::PressRepeat, Self::Press)
        )
    }

    #[must_use]
    pub const fn competes_with(self, other: Self) -> bool {
        matches!(
            (self, other),
            (
                Self::Press,
                Self::Click | Self::DoubleTap | Self::Hold | Self::Drag(_)
            ) | (
                Self::Click | Self::DoubleTap | Self::Hold | Self::Drag(_),
                Self::Press
            ) | (Self::Click, Self::DoubleTap | Self::Hold | Self::Drag(_))
                | (Self::DoubleTap | Self::Hold | Self::Drag(_), Self::Click)
                | (Self::Hold, Self::DoubleTap | Self::Drag(_))
                | (Self::DoubleTap | Self::Drag(_), Self::Hold)
        )
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TriggerConfig {
    pub sequence_window: f64,
    pub double_tap_window: f64,
    pub hold_threshold: f64,
    pub click_slop: f32,
    pub double_tap_slop: f32,
    pub drag_slop: f32,
}

impl Default for TriggerConfig {
    fn default() -> Self {
        Self {
            sequence_window: 1.0,
            double_tap_window: 0.35,
            hold_threshold: 0.45,
            click_slop: 4.0,
            double_tap_slop: 6.0,
            drag_slop: 4.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutBinding<A> {
    pub sequence: InputSequence,
    pub phase: TriggerPhase,
    pub context: Option<String>,
    pub action: A,
}

impl<A> ShortcutBinding<A> {
    #[must_use]
    pub fn press(chord: InputChord, context: Option<&str>, action: A) -> Self {
        Self {
            sequence: InputSequence::single(chord),
            phase: TriggerPhase::Press,
            context: context.map(str::to_owned),
            action,
        }
    }

    #[must_use]
    pub fn new(
        sequence: impl Into<InputSequence>,
        phase: TriggerPhase,
        context: Option<&str>,
        action: A,
    ) -> Self {
        Self {
            sequence: sequence.into(),
            phase,
            context: context.map(str::to_owned),
            action,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ShortcutInputEvent {
    Press {
        chord: InputChord,
        position: Vec2,
        now: f64,
    },
    Repeat {
        chord: InputChord,
        position: Vec2,
        now: f64,
    },
    Release {
        chord: InputChord,
        position: Vec2,
        now: f64,
    },
    Move {
        position: Vec2,
        now: f64,
    },
    Wheel {
        chord: InputChord,
        position: Vec2,
        now: f64,
    },
    Tick {
        now: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutMatch<A> {
    pub action: A,
    pub phase: TriggerPhase,
    pub chord: InputChord,
    pub context: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct PendingSequenceState {
    steps: SmallVec<[InputChord; 4]>,
    started: f64,
}

#[derive(Clone, Debug)]
struct ActivePressState<A> {
    chord: InputChord,
    down_pos: Vec2,
    down_time: f64,
    consumed_by_hold_or_drag: bool,
    exceeded_click_slop: bool,
    deferred_press: Option<ResolvedBinding<A>>,
    has_repeat: Option<ResolvedBinding<A>>,
    hold_candidate: Option<ResolvedBinding<A>>,
    drag_candidates: Vec<(DragDirection, ResolvedBinding<A>)>,
    click_candidate: Option<ResolvedBinding<A>>,
    release_candidate: Option<ResolvedBinding<A>>,
    competes_with_double_tap: bool,
}

#[derive(Clone, Debug)]
struct ResolvedBinding<A> {
    action: A,
    phase: TriggerPhase,
    context: Option<String>,
    priority_rank: usize,
    registration_idx: usize,
}

#[derive(Clone, Debug)]
struct PendingTapState<A> {
    chord: InputChord,
    pos: Vec2,
    down_time: f64,
    deferred_click: Option<ResolvedBinding<A>>,
    deferred_press: Option<ResolvedBinding<A>>,
}

#[derive(Clone, Debug)]
pub struct ShortcutEngine<A> {
    bindings: Vec<ShortcutBinding<A>>,
    config: TriggerConfig,
    pending_sequence: Option<PendingSequenceState>,
    active_press: Option<ActivePressState<A>>,
    pending_tap: Option<PendingTapState<A>>,
}

impl<A: Clone + PartialEq> Default for ShortcutEngine<A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<A: Clone + PartialEq> ShortcutEngine<A> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            bindings: Vec::new(),
            config: TriggerConfig::default(),
            pending_sequence: None,
            active_press: None,
            pending_tap: None,
        }
    }

    #[must_use]
    pub fn with_config(mut self, config: TriggerConfig) -> Self {
        self.config = config;
        self
    }

    #[must_use]
    pub const fn config(&self) -> TriggerConfig {
        self.config
    }

    pub fn bind(&mut self, binding: ShortcutBinding<A>) {
        self.bindings.push(binding);
    }

    pub fn validate_binding(
        binding: &ShortcutBinding<A>,
        exemption: Option<crate::commands::FocusKeyExemption>,
    ) -> Result<(), crate::commands::ReservedFocusKeyError> {
        crate::commands::check_reserved_focus_key(&binding.sequence, exemption)
    }

    pub fn try_bind(
        &mut self,
        binding: ShortcutBinding<A>,
        exemption: Option<crate::commands::FocusKeyExemption>,
    ) -> Result<(), crate::commands::ReservedFocusKeyError> {
        Self::validate_binding(&binding, exemption)?;
        self.bindings.push(binding);
        Ok(())
    }

    pub fn set_bindings(&mut self, bindings: Vec<ShortcutBinding<A>>) {
        self.bindings = bindings;
        self.clear_transient();
    }

    #[must_use]
    pub fn bindings(&self) -> &[ShortcutBinding<A>] {
        &self.bindings
    }

    #[must_use]
    pub fn pending_sequence(&self) -> Option<&[InputChord]> {
        self.pending_sequence.as_ref().map(|p| p.steps.as_slice())
    }

    pub fn clear_transient(&mut self) {
        self.pending_sequence = None;
        self.active_press = None;
        self.pending_tap = None;
    }

    pub fn clear_pending_sequence(&mut self) {
        self.pending_sequence = None;
    }

    pub fn process(
        &mut self,
        event: ShortcutInputEvent,
        context_stack: &[&str],
    ) -> Vec<ShortcutMatch<A>> {
        let mut out = Vec::new();
        match event {
            ShortcutInputEvent::Tick { now } => {
                self.flush_timeouts(now, &mut out);
            }
            ShortcutInputEvent::Move { position, now } => {
                self.flush_timeouts(now, &mut out);
                self.handle_move(position, &mut out);
            }
            ShortcutInputEvent::Wheel {
                chord,
                position: _,
                now,
            } => {
                self.flush_timeouts(now, &mut out);
                self.handle_wheel(chord, context_stack, now, &mut out);
            }
            ShortcutInputEvent::Press {
                chord,
                position,
                now,
            } => {
                self.flush_timeouts(now, &mut out);
                self.handle_press(chord, position, now, context_stack, &mut out);
            }
            ShortcutInputEvent::Repeat {
                chord,
                position: _,
                now,
            } => {
                self.flush_timeouts(now, &mut out);
                self.handle_repeat(chord, now, context_stack, &mut out);
            }
            ShortcutInputEvent::Release {
                chord,
                position,
                now,
            } => {
                self.flush_timeouts(now, &mut out);
                self.handle_release(chord, position, now, &mut out);
            }
        }
        out
    }

    fn flush_timeouts(&mut self, now: f64, out: &mut Vec<ShortcutMatch<A>>) {
        if !now.is_finite() {
            return;
        }
        if let Some(pending) = &self.pending_sequence {
            let dt = now - pending.started;
            if !dt.is_finite() || dt < 0.0 || dt > self.config.sequence_window {
                self.pending_sequence = None;
            }
        }

        if let Some(tap) = &self.pending_tap {
            let dt = now - tap.down_time;
            if !dt.is_finite() || dt < 0.0 || dt > self.config.double_tap_window {
                let tap = self.pending_tap.take().expect("checked Some");
                if let Some(press_b) = tap.deferred_press {
                    out.push(ShortcutMatch {
                        action: press_b.action,
                        phase: press_b.phase,
                        chord: tap.chord,
                        context: press_b.context,
                    });
                } else if let Some(click_b) = tap.deferred_click {
                    out.push(ShortcutMatch {
                        action: click_b.action,
                        phase: click_b.phase,
                        chord: tap.chord,
                        context: click_b.context,
                    });
                }
            }
        }

        if let Some(active) = &mut self.active_press {
            let dt = now - active.down_time;
            if !active.consumed_by_hold_or_drag
                && dt.is_finite()
                && dt >= self.config.hold_threshold
            {
                if let Some(hold_b) = active.hold_candidate.take() {
                    active.consumed_by_hold_or_drag = true;
                    active.deferred_press = None;
                    out.push(ShortcutMatch {
                        action: hold_b.action,
                        phase: TriggerPhase::Hold,
                        chord: active.chord,
                        context: hold_b.context,
                    });
                }
            }
        }
    }

    fn handle_move(&mut self, position: Vec2, out: &mut Vec<ShortcutMatch<A>>) {
        if !position.x.is_finite() || !position.y.is_finite() {
            return;
        }
        let Some(active) = &mut self.active_press else {
            return;
        };
        if active.consumed_by_hold_or_drag {
            return;
        }
        let delta = position - active.down_pos;
        let dist_sq = delta.length_squared();
        let click_slop = if self.config.click_slop.is_finite() {
            self.config.click_slop.max(0.0)
        } else {
            0.0
        };
        if dist_sq > click_slop * click_slop {
            active.exceeded_click_slop = true;
            active.hold_candidate = None;
        }
        let drag_slop = if self.config.drag_slop.is_finite() {
            self.config.drag_slop.max(0.0)
        } else {
            0.0
        };
        if dist_sq < drag_slop * drag_slop {
            return;
        }
        if let Some(idx) = active
            .drag_candidates
            .iter()
            .position(|(dir, _)| dir.matches_delta(delta))
        {
            let (dir, drag_b) = active.drag_candidates.swap_remove(idx);
            active.consumed_by_hold_or_drag = true;
            active.deferred_press = None;
            active.hold_candidate = None;
            out.push(ShortcutMatch {
                action: drag_b.action,
                phase: TriggerPhase::Drag(dir),
                chord: active.chord,
                context: drag_b.context,
            });
        }
    }

    fn handle_wheel(
        &mut self,
        chord: InputChord,
        context_stack: &[&str],
        now: f64,
        out: &mut Vec<ShortcutMatch<A>>,
    ) {
        let chord = chord.normalized();
        if self.try_advance_sequence(chord, context_stack, now, out) {
            return;
        }
        let candidates = self.resolve_single_candidates(chord, context_stack);
        if let Some(b) = candidates
            .into_iter()
            .filter(|c| matches!(c.phase, TriggerPhase::Press | TriggerPhase::Click))
            .max_by_key(|c| (c.priority_rank, c.registration_idx))
        {
            out.push(ShortcutMatch {
                action: b.action,
                phase: b.phase,
                chord,
                context: b.context,
            });
        }
    }

    fn handle_press(
        &mut self,
        chord: InputChord,
        position: Vec2,
        now: f64,
        context_stack: &[&str],
        out: &mut Vec<ShortcutMatch<A>>,
    ) {
        let chord = chord.normalized();
        if self.pending_sequence.is_some() && chord.key.is_escape() && chord.has_no_modifiers() {
            self.pending_sequence = None;
            return;
        }

        if self.try_advance_sequence(chord, context_stack, now, out) {
            return;
        }

        if !position.x.is_finite() || !position.y.is_finite() {
            return;
        }

        if let Some(tap) = self.pending_tap.take() {
            let dt = now - tap.down_time;
            let double_tap_slop = if self.config.double_tap_slop.is_finite() {
                self.config.double_tap_slop.max(0.0)
            } else {
                0.0
            };
            if tap.chord == chord
                && dt.is_finite()
                && dt >= 0.0
                && dt <= self.config.double_tap_window
                && (position - tap.pos).length_squared() <= double_tap_slop * double_tap_slop
            {
                let candidates = self.resolve_single_candidates(chord, context_stack);
                if let Some(dt) = candidates
                    .into_iter()
                    .find(|c| c.phase == TriggerPhase::DoubleTap)
                {
                    out.push(ShortcutMatch {
                        action: dt.action,
                        phase: TriggerPhase::DoubleTap,
                        chord,
                        context: dt.context,
                    });
                    return;
                }
            } else {
                if let Some(press_b) = tap.deferred_press {
                    out.push(ShortcutMatch {
                        action: press_b.action,
                        phase: press_b.phase,
                        chord: tap.chord,
                        context: press_b.context,
                    });
                } else if let Some(click_b) = tap.deferred_click {
                    out.push(ShortcutMatch {
                        action: click_b.action,
                        phase: click_b.phase,
                        chord: tap.chord,
                        context: click_b.context,
                    });
                }
            }
        }

        let candidates = self.resolve_single_candidates(chord, context_stack);
        if candidates.is_empty() {
            if now.is_finite() && self.has_sequence_starting_with(chord, context_stack) {
                self.pending_sequence = Some(PendingSequenceState {
                    steps: smallvec![chord],
                    started: now,
                });
            }
            return;
        }

        let mut press_b: Option<ResolvedBinding<A>> = None;
        let mut repeat_b: Option<ResolvedBinding<A>> = None;
        let mut release_b: Option<ResolvedBinding<A>> = None;
        let mut click_b: Option<ResolvedBinding<A>> = None;
        let mut hold_b: Option<ResolvedBinding<A>> = None;
        let mut has_double_tap = false;
        let mut drag_candidates = Vec::new();

        for cand in candidates {
            match cand.phase {
                TriggerPhase::Press => {
                    if press_b.is_none() {
                        press_b = Some(cand);
                    }
                }
                TriggerPhase::PressRepeat => {
                    if repeat_b.is_none() {
                        repeat_b = Some(cand);
                    }
                }
                TriggerPhase::Release => {
                    if release_b.is_none() {
                        release_b = Some(cand);
                    }
                }
                TriggerPhase::Click => {
                    if click_b.is_none() {
                        click_b = Some(cand);
                    }
                }
                TriggerPhase::DoubleTap => {
                    has_double_tap = true;
                }
                TriggerPhase::Hold => {
                    if hold_b.is_none() {
                        hold_b = Some(cand);
                    }
                }
                TriggerPhase::Drag(dir) => {
                    drag_candidates.push((dir, cand));
                }
            }
        }

        if let (Some(pb), Some(rb)) = (&press_b, &repeat_b) {
            if (rb.priority_rank, rb.registration_idx) > (pb.priority_rank, pb.registration_idx) {
                press_b = None;
            } else {
                repeat_b = None;
            }
        }

        drag_candidates.sort_by_key(|(dir, binding)| {
            core::cmp::Reverse((
                binding.priority_rank,
                dir.specificity(),
                binding.registration_idx,
            ))
        });

        let press_has_competition =
            click_b.is_some() || has_double_tap || hold_b.is_some() || !drag_candidates.is_empty();

        let deferred_press = if let Some(pb) = press_b {
            if press_has_competition {
                Some(pb)
            } else {
                out.push(ShortcutMatch {
                    action: pb.action,
                    phase: TriggerPhase::Press,
                    chord,
                    context: pb.context,
                });
                None
            }
        } else {
            None
        };

        if let Some(ref rb) = repeat_b {
            if !press_has_competition {
                out.push(ShortcutMatch {
                    action: rb.action.clone(),
                    phase: TriggerPhase::PressRepeat,
                    chord,
                    context: rb.context.clone(),
                });
            }
        }

        let need_active_tracking = deferred_press.is_some()
            || repeat_b.is_some()
            || release_b.is_some()
            || click_b.is_some()
            || hold_b.is_some()
            || !drag_candidates.is_empty()
            || has_double_tap;

        if need_active_tracking {
            self.active_press = Some(ActivePressState {
                chord,
                down_pos: position,
                down_time: now,
                consumed_by_hold_or_drag: false,
                exceeded_click_slop: false,
                deferred_press,
                has_repeat: repeat_b,
                hold_candidate: hold_b,
                drag_candidates,
                click_candidate: click_b,
                release_candidate: release_b,
                competes_with_double_tap: has_double_tap,
            });
        }
    }

    fn handle_repeat(
        &mut self,
        chord: InputChord,
        now: f64,
        context_stack: &[&str],
        out: &mut Vec<ShortcutMatch<A>>,
    ) {
        if !now.is_finite() {
            return;
        }
        let chord = chord.normalized();
        let Some(active) = &self.active_press else {
            return;
        };
        if active.down_time.is_finite() && now < active.down_time {
            return;
        }
        if active.chord != chord
            || active.consumed_by_hold_or_drag
            || active.hold_candidate.is_some()
            || active.competes_with_double_tap
        {
            return;
        }
        if let Some(ref rb) = active.has_repeat {
            if Self::context_rank(rb.context.as_deref(), context_stack).is_none() {
                return;
            }
            out.push(ShortcutMatch {
                action: rb.action.clone(),
                phase: TriggerPhase::PressRepeat,
                chord,
                context: rb.context.clone(),
            });
        }
    }

    fn handle_release(
        &mut self,
        chord: InputChord,
        position: Vec2,
        _now: f64,
        out: &mut Vec<ShortcutMatch<A>>,
    ) {
        let Some(active) = self.active_press.take() else {
            return;
        };
        let norm_key = chord.normalized().key;
        if active.chord.key != norm_key {
            self.active_press = Some(active);
            return;
        }

        let matched_chord = active.chord;

        if let Some(rel) = active.release_candidate {
            out.push(ShortcutMatch {
                action: rel.action,
                phase: TriggerPhase::Release,
                chord: matched_chord,
                context: rel.context,
            });
        }

        if active.consumed_by_hold_or_drag {
            return;
        }

        let click_slop = if self.config.click_slop.is_finite() {
            self.config.click_slop.max(0.0)
        } else {
            0.0
        };
        let safe_pos = if position.x.is_finite() && position.y.is_finite() {
            position
        } else {
            active.down_pos
        };
        let within_click_slop = !active.exceeded_click_slop
            && position.x.is_finite()
            && position.y.is_finite()
            && (position - active.down_pos).length_squared() <= click_slop * click_slop;

        if active.competes_with_double_tap {
            self.pending_tap = Some(PendingTapState {
                chord: matched_chord,
                pos: safe_pos,
                down_time: active.down_time,
                deferred_click: if within_click_slop {
                    active.click_candidate
                } else {
                    None
                },
                deferred_press: active.deferred_press,
            });
            return;
        }

        if let Some(pb) = active.deferred_press {
            out.push(ShortcutMatch {
                action: pb.action,
                phase: TriggerPhase::Press,
                chord: matched_chord,
                context: pb.context,
            });
        }

        if within_click_slop {
            if let Some(cb) = active.click_candidate {
                out.push(ShortcutMatch {
                    action: cb.action,
                    phase: TriggerPhase::Click,
                    chord: matched_chord,
                    context: cb.context,
                });
            }
        }
    }

    fn try_advance_sequence(
        &mut self,
        chord: InputChord,
        context_stack: &[&str],
        now: f64,
        out: &mut Vec<ShortcutMatch<A>>,
    ) -> bool {
        let Some(mut pending) = self.pending_sequence.take() else {
            return false;
        };
        let dt = now - pending.started;
        if !dt.is_finite() || dt < 0.0 || dt > self.config.sequence_window {
            return false;
        }
        pending.steps.push(chord);
        let len = pending.steps.len();

        if let Some(matched) = self.find_exact_sequence(&pending.steps, context_stack) {
            out.push(ShortcutMatch {
                action: matched.action,
                phase: matched.phase,
                chord,
                context: matched.context,
            });
            return true;
        }

        let has_longer_prefix = self.bindings.iter().any(|b| {
            b.sequence.len() > len
                && b.sequence.steps()[..len]
                    .iter()
                    .copied()
                    .map(InputChord::normalized)
                    .eq(pending.steps.iter().copied())
                && Self::context_rank(b.context.as_deref(), context_stack).is_some()
        });
        if has_longer_prefix {
            pending.started = now;
            self.pending_sequence = Some(pending);
            return true;
        }

        false
    }

    fn has_sequence_starting_with(&self, chord: InputChord, context_stack: &[&str]) -> bool {
        let norm = chord.normalized();
        self.bindings.iter().any(|b| {
            b.sequence.len() > 1
                && b.sequence.first().map(InputChord::normalized) == Some(norm)
                && Self::context_rank(b.context.as_deref(), context_stack).is_some()
        })
    }

    fn find_exact_sequence(
        &self,
        steps: &[InputChord],
        context_stack: &[&str],
    ) -> Option<ResolvedBinding<A>> {
        let mut best: Option<ResolvedBinding<A>> = None;
        for (idx, b) in self.bindings.iter().enumerate().rev() {
            if b.sequence.len() != steps.len()
                || !b
                    .sequence
                    .steps()
                    .iter()
                    .copied()
                    .map(InputChord::normalized)
                    .eq(steps.iter().copied())
            {
                continue;
            }
            if let Some(rank) = Self::context_rank(b.context.as_deref(), context_stack) {
                if best.as_ref().is_none_or(|cur| rank > cur.priority_rank) {
                    best = Some(ResolvedBinding {
                        action: b.action.clone(),
                        phase: b.phase,
                        context: b.context.clone(),
                        priority_rank: rank,
                        registration_idx: idx,
                    });
                }
            }
        }
        best
    }

    fn resolve_single_candidates(
        &self,
        chord: InputChord,
        context_stack: &[&str],
    ) -> Vec<ResolvedBinding<A>> {
        let norm = chord.normalized();
        let mut best_per_phase: Vec<ResolvedBinding<A>> = Vec::new();
        for (idx, b) in self.bindings.iter().enumerate().rev() {
            if b.sequence.len() != 1 || b.sequence.first().map(InputChord::normalized) != Some(norm)
            {
                continue;
            }
            let Some(rank) = Self::context_rank(b.context.as_deref(), context_stack) else {
                continue;
            };
            if let Some(existing) = best_per_phase.iter_mut().find(|c| c.phase == b.phase) {
                if rank > existing.priority_rank {
                    *existing = ResolvedBinding {
                        action: b.action.clone(),
                        phase: b.phase,
                        context: b.context.clone(),
                        priority_rank: rank,
                        registration_idx: idx,
                    };
                }
            } else {
                best_per_phase.push(ResolvedBinding {
                    action: b.action.clone(),
                    phase: b.phase,
                    context: b.context.clone(),
                    priority_rank: rank,
                    registration_idx: idx,
                });
            }
        }
        best_per_phase
    }

    fn context_rank(binding_ctx: Option<&str>, context_stack: &[&str]) -> Option<usize> {
        match binding_ctx {
            None => Some(0),
            Some(ctx) => context_stack
                .iter()
                .rposition(|active| *active == ctx)
                .map(|idx| idx + 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unified_cross_device_chords_work() {
        let mut engine = ShortcutEngine::<&'static str>::new();
        engine.bind(ShortcutBinding::press(
            InputChord::mouse(MouseButton::X1).with_ctrl(),
            None,
            "nav.back",
        ));
        engine.bind(ShortcutBinding::press(
            InputChord::wheel(WheelDirection::Up).with_ctrl(),
            None,
            "zoom.in",
        ));
        engine.bind(ShortcutBinding::press(
            InputChord::modifier(ModifierKey::Shift),
            None,
            "tool.snap",
        ));

        let m1 = engine.process(
            ShortcutInputEvent::Press {
                chord: InputChord::mouse(MouseButton::X1).with_ctrl(),
                position: Vec2::ZERO,
                now: 0.0,
            },
            &[],
        );
        assert_eq!(m1.len(), 1);
        assert_eq!(m1[0].action, "nav.back");

        let m2 = engine.process(
            ShortcutInputEvent::Wheel {
                chord: InputChord::wheel(WheelDirection::Up).with_ctrl(),
                position: Vec2::ZERO,
                now: 0.1,
            },
            &[],
        );
        assert_eq!(m2.len(), 1);
        assert_eq!(m2[0].action, "zoom.in");

        let m3 = engine.process(
            ShortcutInputEvent::Press {
                chord: InputChord::modifier(ModifierKey::Shift),
                position: Vec2::ZERO,
                now: 0.2,
            },
            &[],
        );
        assert_eq!(m3.len(), 1);
        assert_eq!(m3[0].action, "tool.snap");
    }

    #[test]
    fn n_step_sequence_and_escape_abort_and_timeout() {
        let mut engine = ShortcutEngine::<&'static str>::new();
        let c1 = InputChord::character('k').with_ctrl();
        let c2 = InputChord::character('m').with_ctrl();
        let c3 = InputChord::character('z').with_ctrl();
        engine.bind(ShortcutBinding::new(
            [c1, c2, c3],
            TriggerPhase::Press,
            None,
            "three.step",
        ));

        assert!(
            engine
                .process(
                    ShortcutInputEvent::Press {
                        chord: c1,
                        position: Vec2::ZERO,
                        now: 0.0
                    },
                    &[]
                )
                .is_empty()
        );
        assert_eq!(engine.pending_sequence().map(<[InputChord]>::len), Some(1));

        assert!(
            engine
                .process(
                    ShortcutInputEvent::Press {
                        chord: c2,
                        position: Vec2::ZERO,
                        now: 0.2
                    },
                    &[]
                )
                .is_empty()
        );
        assert_eq!(engine.pending_sequence().map(<[InputChord]>::len), Some(2));

        let m = engine.process(
            ShortcutInputEvent::Press {
                chord: c3,
                position: Vec2::ZERO,
                now: 0.4,
            },
            &[],
        );
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].action, "three.step");
        assert!(engine.pending_sequence().is_none());

        engine.process(
            ShortcutInputEvent::Press {
                chord: c1,
                position: Vec2::ZERO,
                now: 1.0,
            },
            &[],
        );
        assert!(engine.pending_sequence().is_some());
        engine.process(
            ShortcutInputEvent::Press {
                chord: InputChord::named("Escape"),
                position: Vec2::ZERO,
                now: 1.1,
            },
            &[],
        );
        assert!(engine.pending_sequence().is_none());

        engine.process(
            ShortcutInputEvent::Press {
                chord: c1,
                position: Vec2::ZERO,
                now: 2.0,
            },
            &[],
        );
        let expired = engine.process(
            ShortcutInputEvent::Press {
                chord: c2,
                position: Vec2::ZERO,
                now: 5.0,
            },
            &[],
        );
        assert!(expired.is_empty());
        assert!(engine.pending_sequence().is_none());
    }

    #[test]
    fn zero_latency_press_when_no_competition() {
        let mut engine = ShortcutEngine::<&'static str>::new();
        let key = InputChord::character('s').with_ctrl();
        engine.bind(ShortcutBinding::press(key, None, "file.save"));

        let m = engine.process(
            ShortcutInputEvent::Press {
                chord: key,
                position: Vec2::ZERO,
                now: 10.0,
            },
            &[],
        );
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].action, "file.save");
        assert_eq!(m[0].phase, TriggerPhase::Press);
    }

    #[test]
    fn click_hold_drag_and_double_tap_disambiguation() {
        let mut engine = ShortcutEngine::<&'static str>::new();
        let btn = InputChord::mouse(MouseButton::Middle);
        engine.bind(ShortcutBinding::new(
            btn,
            TriggerPhase::Click,
            None,
            "mid.click",
        ));
        engine.bind(ShortcutBinding::new(
            btn,
            TriggerPhase::Hold,
            None,
            "mid.hold",
        ));
        engine.bind(ShortcutBinding::new(
            btn,
            TriggerPhase::Drag(DragDirection::Any),
            None,
            "mid.drag",
        ));
        engine.bind(ShortcutBinding::new(
            btn,
            TriggerPhase::DoubleTap,
            None,
            "mid.double",
        ));

        engine.process(
            ShortcutInputEvent::Press {
                chord: btn,
                position: Vec2::new(0.0, 0.0),
                now: 0.0,
            },
            &[],
        );
        let drag_m = engine.process(
            ShortcutInputEvent::Move {
                position: Vec2::new(10.0, 0.0),
                now: 0.05,
            },
            &[],
        );
        assert_eq!(drag_m.len(), 1);
        assert_eq!(drag_m[0].action, "mid.drag");
        let up_after_drag = engine.process(
            ShortcutInputEvent::Release {
                chord: btn,
                position: Vec2::new(10.0, 0.0),
                now: 0.1,
            },
            &[],
        );
        assert!(up_after_drag.is_empty());

        engine.process(
            ShortcutInputEvent::Press {
                chord: btn,
                position: Vec2::ZERO,
                now: 1.0,
            },
            &[],
        );
        let hold_m = engine.process(ShortcutInputEvent::Tick { now: 1.6 }, &[]);
        assert_eq!(hold_m.len(), 1);
        assert_eq!(hold_m[0].action, "mid.hold");
        engine.process(
            ShortcutInputEvent::Release {
                chord: btn,
                position: Vec2::ZERO,
                now: 1.7,
            },
            &[],
        );

        engine.process(
            ShortcutInputEvent::Press {
                chord: btn,
                position: Vec2::ZERO,
                now: 3.0,
            },
            &[],
        );
        engine.process(
            ShortcutInputEvent::Release {
                chord: btn,
                position: Vec2::ZERO,
                now: 3.05,
            },
            &[],
        );
        let dt_m = engine.process(
            ShortcutInputEvent::Press {
                chord: btn,
                position: Vec2::ZERO,
                now: 3.15,
            },
            &[],
        );
        assert_eq!(dt_m.len(), 1);
        assert_eq!(dt_m[0].action, "mid.double");
        engine.process(
            ShortcutInputEvent::Release {
                chord: btn,
                position: Vec2::ZERO,
                now: 3.2,
            },
            &[],
        );

        engine.process(
            ShortcutInputEvent::Press {
                chord: btn,
                position: Vec2::ZERO,
                now: 5.0,
            },
            &[],
        );
        let up_single = engine.process(
            ShortcutInputEvent::Release {
                chord: btn,
                position: Vec2::ZERO,
                now: 5.05,
            },
            &[],
        );
        assert!(up_single.is_empty(), "DoubleTap 竞争下松开时需等待时间窗");
        let click_m = engine.process(ShortcutInputEvent::Tick { now: 5.5 }, &[]);
        assert_eq!(click_m.len(), 1);
        assert_eq!(click_m[0].action, "mid.click");
    }

    #[test]
    fn press_repeat_and_release_phases_work() {
        let mut engine = ShortcutEngine::<&'static str>::new();
        let key = InputChord::named("Space");
        engine.bind(ShortcutBinding::new(
            key,
            TriggerPhase::PressRepeat,
            None,
            "step.repeat",
        ));
        engine.bind(ShortcutBinding::new(
            key,
            TriggerPhase::Release,
            None,
            "step.release",
        ));

        let p = engine.process(
            ShortcutInputEvent::Press {
                chord: key,
                position: Vec2::ZERO,
                now: 0.0,
            },
            &[],
        );
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].phase, TriggerPhase::PressRepeat);

        let r1 = engine.process(
            ShortcutInputEvent::Repeat {
                chord: key,
                position: Vec2::ZERO,
                now: 0.2,
            },
            &[],
        );
        assert_eq!(r1.len(), 1);
        assert_eq!(r1[0].phase, TriggerPhase::PressRepeat);

        let rel = engine.process(
            ShortcutInputEvent::Release {
                chord: key,
                position: Vec2::ZERO,
                now: 0.3,
            },
            &[],
        );
        assert_eq!(rel.len(), 1);
        assert_eq!(rel[0].phase, TriggerPhase::Release);
    }

    #[test]
    fn context_stack_bubbles_innermost_first() {
        let mut engine = ShortcutEngine::<&'static str>::new();
        let key = InputChord::character('c').with_ctrl();
        engine.bind(ShortcutBinding::press(key, None, "global.copy"));
        engine.bind(ShortcutBinding::press(key, Some("Pane"), "pane.copy"));
        engine.bind(ShortcutBinding::press(key, Some("TextInput"), "text.copy"));

        let m = engine.process(
            ShortcutInputEvent::Press {
                chord: key,
                position: Vec2::ZERO,
                now: 0.0,
            },
            &["Window", "Pane", "TextInput"],
        );
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].action, "text.copy");

        let m2 = engine.process(
            ShortcutInputEvent::Press {
                chord: key,
                position: Vec2::ZERO,
                now: 0.1,
            },
            &["Window", "Pane"],
        );
        assert_eq!(m2.len(), 1);
        assert_eq!(m2[0].action, "pane.copy");
    }

    #[test]
    fn single_step_sequence_has_zero_heap_allocation() {
        let seq = InputSequence::single(InputChord::character('a').with_ctrl());
        assert!(!seq.0.spilled());
        assert_eq!(seq.len(), 1);
    }

    #[test]
    fn releasing_modifier_before_primary_key_clears_active_press_and_prevents_phantom_hold() {
        let mut engine = ShortcutEngine::<&'static str>::new();
        let key_chord = InputChord::character('k').with_ctrl();
        engine.bind(ShortcutBinding::new(
            key_chord,
            TriggerPhase::Click,
            None,
            "kb.click",
        ));
        engine.bind(ShortcutBinding::new(
            key_chord,
            TriggerPhase::Hold,
            None,
            "kb.hold",
        ));

        let mouse_chord = InputChord::mouse(MouseButton::Middle).with_ctrl();
        engine.bind(ShortcutBinding::new(
            mouse_chord,
            TriggerPhase::Hold,
            None,
            "mouse.hold",
        ));

        assert!(
            engine
                .process(
                    ShortcutInputEvent::Press {
                        chord: key_chord,
                        position: Vec2::ZERO,
                        now: 0.0,
                    },
                    &[]
                )
                .is_empty()
        );
        assert!(
            engine
                .process(
                    ShortcutInputEvent::Release {
                        chord: InputChord::modifier(ModifierKey::Ctrl),
                        position: Vec2::ZERO,
                        now: 0.05,
                    },
                    &[]
                )
                .is_empty()
        );
        let rel_kb = engine.process(
            ShortcutInputEvent::Release {
                chord: InputChord::character('k'),
                position: Vec2::ZERO,
                now: 0.1,
            },
            &[],
        );
        assert_eq!(rel_kb.len(), 1);
        assert_eq!(rel_kb[0].action, "kb.click");
        assert_eq!(rel_kb[0].phase, TriggerPhase::Click);
        assert_eq!(rel_kb[0].chord, key_chord);
        assert!(
            engine
                .process(ShortcutInputEvent::Tick { now: 1.0 }, &[])
                .is_empty()
        );

        assert!(
            engine
                .process(
                    ShortcutInputEvent::Press {
                        chord: mouse_chord,
                        position: Vec2::new(10.0, 20.0),
                        now: 2.0,
                    },
                    &[]
                )
                .is_empty()
        );
        assert!(
            engine
                .process(
                    ShortcutInputEvent::Release {
                        chord: InputChord::modifier(ModifierKey::Ctrl),
                        position: Vec2::new(10.0, 20.0),
                        now: 2.05,
                    },
                    &[]
                )
                .is_empty()
        );
        assert!(
            engine
                .process(
                    ShortcutInputEvent::Release {
                        chord: InputChord::mouse(MouseButton::Middle),
                        position: Vec2::new(10.0, 20.0),
                        now: 2.1,
                    },
                    &[]
                )
                .is_empty()
        );
        assert!(
            engine
                .process(ShortcutInputEvent::Tick { now: 3.0 }, &[])
                .is_empty()
        );
    }

    #[test]
    fn drag_out_and_return_to_origin_suppresses_click() {
        let mut engine = ShortcutEngine::<&'static str>::new();
        let mid = InputChord::mouse(MouseButton::Middle);
        engine.bind(ShortcutBinding::new(
            mid,
            TriggerPhase::Click,
            None,
            "mid.click",
        ));

        engine.process(
            ShortcutInputEvent::Press {
                chord: mid,
                position: Vec2::new(50.0, 50.0),
                now: 0.0,
            },
            &[],
        );
        engine.process(
            ShortcutInputEvent::Move {
                position: Vec2::new(120.0, 50.0),
                now: 0.05,
            },
            &[],
        );
        engine.process(
            ShortcutInputEvent::Move {
                position: Vec2::new(50.0, 50.0),
                now: 0.1,
            },
            &[],
        );
        let up = engine.process(
            ShortcutInputEvent::Release {
                chord: mid,
                position: Vec2::new(50.0, 50.0),
                now: 0.12,
            },
            &[],
        );
        assert!(
            up.is_empty(),
            "dragging past slop and returning to origin must not trigger Click"
        );
    }

    #[test]
    fn repeat_events_isolate_press_preserve_hold_and_drive_press_repeat() {
        let mut press_engine = ShortcutEngine::<&'static str>::new();
        let ctrl_w = InputChord::character('w').with_ctrl();
        press_engine.bind(ShortcutBinding::press(ctrl_w, None, "tab.close"));

        let first = press_engine.process(
            ShortcutInputEvent::Press {
                chord: ctrl_w,
                position: Vec2::ZERO,
                now: 0.0,
            },
            &[],
        );
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].action, "tab.close");
        for step in 1..=4 {
            let rep = press_engine.process(
                ShortcutInputEvent::Repeat {
                    chord: ctrl_w,
                    position: Vec2::ZERO,
                    now: f64::from(step) * 0.1,
                },
                &[],
            );
            assert!(
                rep.is_empty(),
                "Repeat must not re-fire TriggerPhase::Press"
            );
        }

        let mut hold_engine = ShortcutEngine::<&'static str>::new();
        let key_h = InputChord::character('h').with_ctrl();
        hold_engine.bind(ShortcutBinding::press(key_h, None, "h.press"));
        hold_engine.bind(ShortcutBinding::new(
            key_h,
            TriggerPhase::Hold,
            None,
            "h.hold",
        ));

        assert!(
            hold_engine
                .process(
                    ShortcutInputEvent::Press {
                        chord: key_h,
                        position: Vec2::ZERO,
                        now: 1.0,
                    },
                    &[]
                )
                .is_empty()
        );
        assert!(
            hold_engine
                .process(
                    ShortcutInputEvent::Repeat {
                        chord: key_h,
                        position: Vec2::ZERO,
                        now: 1.2,
                    },
                    &[]
                )
                .is_empty()
        );
        assert!(
            hold_engine
                .process(
                    ShortcutInputEvent::Repeat {
                        chord: key_h,
                        position: Vec2::ZERO,
                        now: 1.4,
                    },
                    &[]
                )
                .is_empty()
        );
        let hold_hit = hold_engine.process(
            ShortcutInputEvent::Repeat {
                chord: key_h,
                position: Vec2::ZERO,
                now: 1.5,
            },
            &[],
        );
        assert_eq!(hold_hit.len(), 1);
        assert_eq!(hold_hit[0].action, "h.hold");
        assert_eq!(hold_hit[0].phase, TriggerPhase::Hold);
        assert!(
            hold_engine
                .process(
                    ShortcutInputEvent::Repeat {
                        chord: key_h,
                        position: Vec2::ZERO,
                        now: 1.6,
                    },
                    &[]
                )
                .is_empty()
        );
        assert!(
            hold_engine
                .process(
                    ShortcutInputEvent::Release {
                        chord: key_h,
                        position: Vec2::ZERO,
                        now: 1.7,
                    },
                    &[]
                )
                .is_empty()
        );

        let mut repeat_engine = ShortcutEngine::<&'static str>::new();
        let arrow = InputChord::named("ArrowDown");
        repeat_engine.bind(ShortcutBinding::new(
            arrow,
            TriggerPhase::PressRepeat,
            None,
            "nav.down",
        ));
        assert_eq!(
            repeat_engine
                .process(
                    ShortcutInputEvent::Press {
                        chord: arrow,
                        position: Vec2::ZERO,
                        now: 2.0,
                    },
                    &[]
                )
                .len(),
            1
        );
        assert_eq!(
            repeat_engine
                .process(
                    ShortcutInputEvent::Repeat {
                        chord: arrow,
                        position: Vec2::ZERO,
                        now: 2.1,
                    },
                    &[]
                )
                .len(),
            1
        );
        assert!(
            repeat_engine
                .process(
                    ShortcutInputEvent::Release {
                        chord: arrow,
                        position: Vec2::ZERO,
                        now: 2.2,
                    },
                    &[]
                )
                .is_empty()
        );
        assert!(
            repeat_engine
                .process(
                    ShortcutInputEvent::Repeat {
                        chord: arrow,
                        position: Vec2::ZERO,
                        now: 2.3,
                    },
                    &[]
                )
                .is_empty()
        );
    }

    #[test]
    fn move_drives_directional_drag_and_respects_slop_threshold() {
        let mut engine = ShortcutEngine::<&'static str>::new();
        let right_btn = InputChord::mouse(MouseButton::Right);
        engine.bind(ShortcutBinding::new(
            right_btn,
            TriggerPhase::Click,
            None,
            "r.click",
        ));
        engine.bind(ShortcutBinding::new(
            right_btn,
            TriggerPhase::Drag(DragDirection::Right),
            None,
            "r.drag_right",
        ));
        engine.bind(ShortcutBinding::new(
            right_btn,
            TriggerPhase::Hold,
            None,
            "r.hold",
        ));

        engine.process(
            ShortcutInputEvent::Press {
                chord: right_btn,
                position: Vec2::new(10.0, 10.0),
                now: 0.0,
            },
            &[],
        );
        assert!(
            engine
                .process(
                    ShortcutInputEvent::Move {
                        position: Vec2::new(12.0, 10.0),
                        now: 0.02,
                    },
                    &[]
                )
                .is_empty()
        );
        let click_m = engine.process(
            ShortcutInputEvent::Release {
                chord: right_btn,
                position: Vec2::new(12.0, 10.0),
                now: 0.05,
            },
            &[],
        );
        assert_eq!(click_m.len(), 1);
        assert_eq!(click_m[0].action, "r.click");

        engine.process(
            ShortcutInputEvent::Press {
                chord: right_btn,
                position: Vec2::new(50.0, 50.0),
                now: 1.0,
            },
            &[],
        );
        assert!(
            engine
                .process(
                    ShortcutInputEvent::Move {
                        position: Vec2::new(30.0, 50.0),
                        now: 1.05,
                    },
                    &[]
                )
                .is_empty()
        );
        assert!(
            engine
                .process(
                    ShortcutInputEvent::Release {
                        chord: right_btn,
                        position: Vec2::new(30.0, 50.0),
                        now: 1.1,
                    },
                    &[]
                )
                .is_empty()
        );

        engine.process(
            ShortcutInputEvent::Press {
                chord: right_btn,
                position: Vec2::new(50.0, 50.0),
                now: 2.0,
            },
            &[],
        );
        let drag_m = engine.process(
            ShortcutInputEvent::Move {
                position: Vec2::new(62.0, 51.0),
                now: 2.05,
            },
            &[],
        );
        assert_eq!(drag_m.len(), 1);
        assert_eq!(drag_m[0].action, "r.drag_right");
        assert_eq!(drag_m[0].phase, TriggerPhase::Drag(DragDirection::Right));
        assert!(
            engine
                .process(ShortcutInputEvent::Tick { now: 2.8 }, &[])
                .is_empty()
        );
        assert!(
            engine
                .process(
                    ShortcutInputEvent::Release {
                        chord: right_btn,
                        position: Vec2::new(62.0, 51.0),
                        now: 2.9,
                    },
                    &[]
                )
                .is_empty()
        );
    }

    #[test]
    fn clear_transient_resets_sequence_active_press_and_pending_tap() {
        let mut engine = ShortcutEngine::<&'static str>::new();
        let seq_a = InputChord::character('k').with_ctrl();
        let seq_b = InputChord::character('s').with_ctrl();
        engine.bind(ShortcutBinding::new(
            [seq_a, seq_b],
            TriggerPhase::Press,
            None,
            "seq.open",
        ));

        let mid = InputChord::mouse(MouseButton::Middle);
        engine.bind(ShortcutBinding::new(
            mid,
            TriggerPhase::Click,
            None,
            "mid.click",
        ));
        engine.bind(ShortcutBinding::new(
            mid,
            TriggerPhase::Hold,
            None,
            "mid.hold",
        ));
        engine.bind(ShortcutBinding::new(
            mid,
            TriggerPhase::DoubleTap,
            None,
            "mid.double",
        ));
        engine.bind(ShortcutBinding::new(
            mid,
            TriggerPhase::Release,
            None,
            "mid.release",
        ));

        engine.process(
            ShortcutInputEvent::Press {
                chord: seq_a,
                position: Vec2::ZERO,
                now: 0.0,
            },
            &[],
        );
        assert!(engine.pending_sequence().is_some());
        engine.clear_transient();
        assert!(engine.pending_sequence().is_none());
        assert!(
            engine
                .process(
                    ShortcutInputEvent::Press {
                        chord: seq_b,
                        position: Vec2::ZERO,
                        now: 0.1,
                    },
                    &[]
                )
                .is_empty()
        );

        engine.process(
            ShortcutInputEvent::Press {
                chord: mid,
                position: Vec2::ZERO,
                now: 1.0,
            },
            &[],
        );
        engine.clear_transient();
        assert!(
            engine
                .process(ShortcutInputEvent::Tick { now: 2.0 }, &[])
                .is_empty()
        );
        assert!(
            engine
                .process(
                    ShortcutInputEvent::Release {
                        chord: mid,
                        position: Vec2::ZERO,
                        now: 2.1,
                    },
                    &[]
                )
                .is_empty()
        );

        engine.process(
            ShortcutInputEvent::Press {
                chord: mid,
                position: Vec2::ZERO,
                now: 3.0,
            },
            &[],
        );
        let rel = engine.process(
            ShortcutInputEvent::Release {
                chord: mid,
                position: Vec2::ZERO,
                now: 3.05,
            },
            &[],
        );
        assert_eq!(rel.len(), 1);
        assert_eq!(rel[0].phase, TriggerPhase::Release);

        engine.clear_transient();
        assert!(
            engine
                .process(ShortcutInputEvent::Tick { now: 3.5 }, &[])
                .is_empty()
        );
        let fresh_press = engine.process(
            ShortcutInputEvent::Press {
                chord: mid,
                position: Vec2::ZERO,
                now: 3.1,
            },
            &[],
        );
        assert!(fresh_press.is_empty());
    }

    #[test]
    fn moving_past_click_slop_cancels_mouse_hold_candidate() {
        let mut engine = ShortcutEngine::<&'static str>::new();
        let left = InputChord::mouse(MouseButton::Left);
        engine.bind(ShortcutBinding::new(
            left,
            TriggerPhase::Hold,
            None,
            "mouse.left.hold",
        ));

        assert!(
            engine
                .process(
                    ShortcutInputEvent::Press {
                        chord: left,
                        position: Vec2::new(100.0, 50.0),
                        now: 0.0,
                    },
                    &[],
                )
                .is_empty()
        );
        assert!(
            engine
                .process(
                    ShortcutInputEvent::Move {
                        position: Vec2::new(140.0, 50.0),
                        now: 0.05,
                    },
                    &[],
                )
                .is_empty()
        );
        let after_hold = engine.process(ShortcutInputEvent::Tick { now: 1.0 }, &[]);
        assert!(
            after_hold.is_empty(),
            "dragging past click_slop and holding still must not fire TriggerPhase::Hold"
        );
    }

    #[test]
    fn shortcut_engine_try_bind_and_validate_binding_guard_reserved_keys() {
        use crate::commands::{FocusKeyExemption, ReservedFocusKeyError};

        let mut engine = ShortcutEngine::<&'static str>::new();
        let exemption = FocusKeyExemption {
            captures_tab: true,
            has_escapable_f6_landmark: true,
        };

        let bare_f6 =
            ShortcutBinding::new(InputChord::function(6), TriggerPhase::Press, None, "bad.f6");
        let shift_f6 = ShortcutBinding::new(
            InputChord::function(6).with_shift(),
            TriggerPhase::Press,
            None,
            "bad.shift_f6",
        );
        let bare_tab = ShortcutBinding::new(
            InputChord::named("Tab"),
            TriggerPhase::Press,
            None,
            "tab.action",
        );
        let ctrl_tab = ShortcutBinding::new(
            InputChord::named("Tab").with_ctrl(),
            TriggerPhase::Press,
            None,
            "ok.ctrl_tab",
        );
        let chord_then_tab = ShortcutBinding::new(
            InputSequence::from([
                InputChord::character('k').with_ctrl(),
                InputChord::named("Tab"),
            ]),
            TriggerPhase::Press,
            None,
            "ok.seq_tab",
        );

        assert_eq!(
            ShortcutEngine::validate_binding(&bare_f6, None),
            Err(ReservedFocusKeyError::BareF6Forbidden)
        );
        assert_eq!(
            engine.try_bind(bare_f6, Some(exemption)),
            Err(ReservedFocusKeyError::BareF6Forbidden)
        );
        assert_eq!(
            engine.try_bind(shift_f6, Some(exemption)),
            Err(ReservedFocusKeyError::BareF6Forbidden)
        );
        assert!(engine.bindings().is_empty());

        assert_eq!(
            engine.try_bind(bare_tab.clone(), None),
            Err(ReservedFocusKeyError::BareTabForbidden)
        );
        assert!(engine.bindings().is_empty());

        assert_eq!(engine.try_bind(bare_tab, Some(exemption)), Ok(()));
        assert_eq!(engine.try_bind(ctrl_tab, None), Ok(()));
        assert_eq!(engine.try_bind(chord_then_tab, None), Ok(()));
        assert_eq!(engine.bindings().len(), 3);
    }

    #[test]
    fn shortcut_engine_guards_non_finite_positions_and_clock_rollback() {
        let mut engine = ShortcutEngine::new();
        let chord = InputChord::character('g');
        engine.bind(ShortcutBinding::new(
            InputSequence::single(chord),
            TriggerPhase::DoubleTap,
            None,
            "double_g",
        ));
        engine.bind(ShortcutBinding::new(
            InputSequence::single(chord),
            TriggerPhase::Click,
            None,
            "click_g",
        ));

        assert!(
            engine
                .process(
                    ShortcutInputEvent::Press {
                        chord,
                        position: Vec2::new(f32::NAN, 0.0),
                        now: 1.0,
                    },
                    &[],
                )
                .is_empty()
        );

        let _ = engine.process(
            ShortcutInputEvent::Press {
                chord,
                position: Vec2::new(10.0, 10.0),
                now: 2.0,
            },
            &[],
        );
        let _ = engine.process(
            ShortcutInputEvent::Move {
                position: Vec2::new(f32::INFINITY, 10.0),
                now: 2.01,
            },
            &[],
        );
        let _ = engine.process(
            ShortcutInputEvent::Release {
                chord,
                position: Vec2::new(10.0, 10.0),
                now: 2.05,
            },
            &[],
        );
        let matches = engine.process(
            ShortcutInputEvent::Press {
                chord,
                position: Vec2::new(10.0, 10.0),
                now: 1.5,
            },
            &[],
        );
        assert!(matches.iter().all(|m| m.phase != TriggerPhase::DoubleTap));
    }
}
