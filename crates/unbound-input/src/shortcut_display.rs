#![forbid(unsafe_op_in_unsafe_fn)]

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::commands::EffectiveBinding;
use crate::shortcut::{
    DragDirection, InputChord, InputKey, InputSequence, ModifierKey, MouseButton, TriggerPhase,
    WheelDirection,
};

const MAX_SHORTCUT_STR_BYTES: usize = 512;

const MAX_UNKNOWN_KEY_CHARS: usize = 24;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyDisplayDialect {
    Windows,
    MacOs,
    Linux,
    CompactSymbols,
}

impl Default for KeyDisplayDialect {
    fn default() -> Self {
        Self::host_default()
    }
}

impl KeyDisplayDialect {
    #[must_use]
    pub const fn host_default() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else {
            Self::Windows
        }
    }

    #[must_use]
    pub const fn is_compact(self) -> bool {
        matches!(self, Self::CompactSymbols)
    }

    #[must_use]
    pub const fn modifier_label(self, modifier: ModifierKey) -> &'static str {
        match (self, modifier) {
            (Self::CompactSymbols, ModifierKey::Ctrl) => "⌃",
            (Self::CompactSymbols, ModifierKey::Alt) => "⌥",
            (Self::CompactSymbols, ModifierKey::Shift) => "⇧",
            (Self::CompactSymbols, ModifierKey::Meta) => "⌘",
            (Self::MacOs, ModifierKey::Ctrl) => "Ctrl",
            (Self::MacOs, ModifierKey::Alt) => "Opt",
            (Self::MacOs, ModifierKey::Shift) => "Shift",
            (Self::MacOs, ModifierKey::Meta) => "Cmd",
            (Self::Windows, ModifierKey::Ctrl) | (Self::Linux, ModifierKey::Ctrl) => "Ctrl",
            (Self::Windows, ModifierKey::Alt) | (Self::Linux, ModifierKey::Alt) => "Alt",
            (Self::Windows, ModifierKey::Shift) | (Self::Linux, ModifierKey::Shift) => "Shift",
            (Self::Windows, ModifierKey::Meta) => "Win",
            (Self::Linux, ModifierKey::Meta) => "Super",
        }
    }

    #[must_use]
    pub const fn modifier_a11y_label(self, modifier: ModifierKey) -> &'static str {
        match (self, modifier) {
            (_, ModifierKey::Ctrl) => "Control",
            (Self::MacOs | Self::CompactSymbols, ModifierKey::Alt) => "Option",
            (Self::Windows | Self::Linux, ModifierKey::Alt) => "Alt",
            (_, ModifierKey::Shift) => "Shift",
            (Self::Windows, ModifierKey::Meta) => "Windows",
            (Self::Linux, ModifierKey::Meta) => "Super",
            (Self::MacOs | Self::CompactSymbols, ModifierKey::Meta) => "Command",
        }
    }

    #[must_use]
    pub fn mouse_button_label(self, button: MouseButton) -> String {
        match button {
            MouseButton::Left => "Left Click".to_owned(),
            MouseButton::Right => "Right Click".to_owned(),
            MouseButton::Middle => "Middle Click".to_owned(),
            MouseButton::X1 => "Mouse Back".to_owned(),
            MouseButton::X2 => "Mouse Forward".to_owned(),
            MouseButton::Other(code) => format!("Mouse {code}"),
        }
    }

    #[must_use]
    pub fn mouse_button_a11y_label(self, button: MouseButton) -> String {
        match button {
            MouseButton::Left => "Left Mouse Button".to_owned(),
            MouseButton::Right => "Right Mouse Button".to_owned(),
            MouseButton::Middle => "Middle Mouse Button".to_owned(),
            MouseButton::X1 => "Mouse Back Button".to_owned(),
            MouseButton::X2 => "Mouse Forward Button".to_owned(),
            MouseButton::Other(code) => format!("Mouse Button {code}"),
        }
    }

    #[must_use]
    pub const fn wheel_direction_label(self, direction: WheelDirection) -> &'static str {
        match (self, direction) {
            (Self::CompactSymbols, WheelDirection::Up) => "Wheel ↑",
            (Self::CompactSymbols, WheelDirection::Down) => "Wheel ↓",
            (Self::CompactSymbols, WheelDirection::Left) => "Wheel ←",
            (Self::CompactSymbols, WheelDirection::Right) => "Wheel →",
            (_, WheelDirection::Up) => "Wheel Up",
            (_, WheelDirection::Down) => "Wheel Down",
            (_, WheelDirection::Left) => "Wheel Left",
            (_, WheelDirection::Right) => "Wheel Right",
        }
    }

    #[must_use]
    pub const fn wheel_direction_a11y_label(self, direction: WheelDirection) -> &'static str {
        match direction {
            WheelDirection::Up => "Mouse Wheel Up",
            WheelDirection::Down => "Mouse Wheel Down",
            WheelDirection::Left => "Mouse Wheel Left",
            WheelDirection::Right => "Mouse Wheel Right",
        }
    }
}

#[must_use]
pub fn normalize_key_label(raw: &str, dialect: KeyDisplayDialect) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => dialect.modifier_label(ModifierKey::Ctrl).to_owned(),
        "alt" | "option" | "opt" => dialect.modifier_label(ModifierKey::Alt).to_owned(),
        "shift" => dialect.modifier_label(ModifierKey::Shift).to_owned(),
        "meta" | "win" | "windows" | "super" | "cmd" | "command" => {
            dialect.modifier_label(ModifierKey::Meta).to_owned()
        }
        "esc" | "escape" => {
            if dialect.is_compact() {
                "⎋".to_owned()
            } else {
                "Esc".to_owned()
            }
        }
        "enter" | "return" => {
            if dialect.is_compact() {
                "↵".to_owned()
            } else {
                "Enter".to_owned()
            }
        }
        "space" | " " => {
            if dialect.is_compact() {
                "␣".to_owned()
            } else {
                "Space".to_owned()
            }
        }
        "tab" => {
            if dialect.is_compact() {
                "⇥".to_owned()
            } else {
                "Tab".to_owned()
            }
        }
        "backspace" => {
            if dialect.is_compact() {
                "⌫".to_owned()
            } else {
                "Backspace".to_owned()
            }
        }
        "del" | "delete" => {
            if dialect.is_compact() {
                "⌦".to_owned()
            } else {
                "Del".to_owned()
            }
        }
        "arrowup" | "up" => {
            if dialect.is_compact() {
                "↑".to_owned()
            } else {
                "Up".to_owned()
            }
        }
        "arrowdown" | "down" => {
            if dialect.is_compact() {
                "↓".to_owned()
            } else {
                "Down".to_owned()
            }
        }
        "arrowleft" | "left" => {
            if dialect.is_compact() {
                "←".to_owned()
            } else {
                "Left".to_owned()
            }
        }
        "arrowright" | "right" => {
            if dialect.is_compact() {
                "→".to_owned()
            } else {
                "Right".to_owned()
            }
        }
        "pageup" | "pgup" => {
            if dialect.is_compact() {
                "⇞".to_owned()
            } else {
                "PageUp".to_owned()
            }
        }
        "pagedown" | "pgdn" => {
            if dialect.is_compact() {
                "⇟".to_owned()
            } else {
                "PageDown".to_owned()
            }
        }
        "home" => {
            if dialect.is_compact() {
                "↖".to_owned()
            } else {
                "Home".to_owned()
            }
        }
        "end" => {
            if dialect.is_compact() {
                "↘".to_owned()
            } else {
                "End".to_owned()
            }
        }
        "ins" | "insert" => "Ins".to_owned(),
        "capslock" => "CapsLock".to_owned(),
        "printscreen" | "prtsc" => "PrtSc".to_owned(),
        "contextmenu" | "menu" => "Menu".to_owned(),
        other if other.chars().count() == 1 => trimmed.to_uppercase(),
        other if is_function_key_str(other).is_some() => other.to_ascii_uppercase(),
        _ => {
            let mut chars = trimmed.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
    }
}

fn key_a11y_label(canonical: &str, dialect: KeyDisplayDialect) -> String {
    match canonical.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => dialect.modifier_a11y_label(ModifierKey::Ctrl).to_owned(),
        "alt" | "option" | "opt" => dialect.modifier_a11y_label(ModifierKey::Alt).to_owned(),
        "shift" => dialect.modifier_a11y_label(ModifierKey::Shift).to_owned(),
        "meta" | "win" | "windows" | "super" | "cmd" | "command" => {
            dialect.modifier_a11y_label(ModifierKey::Meta).to_owned()
        }
        "esc" | "escape" => "Escape".to_owned(),
        "enter" | "return" => "Enter".to_owned(),
        "space" => "Space".to_owned(),
        "tab" => "Tab".to_owned(),
        "backspace" => "Backspace".to_owned(),
        "del" | "delete" => "Delete".to_owned(),
        "arrowup" | "up" => "Up Arrow".to_owned(),
        "arrowdown" | "down" => "Down Arrow".to_owned(),
        "arrowleft" | "left" => "Left Arrow".to_owned(),
        "arrowright" | "right" => "Right Arrow".to_owned(),
        "pageup" | "pgup" => "Page Up".to_owned(),
        "pagedown" | "pgdn" => "Page Down".to_owned(),
        "home" => "Home".to_owned(),
        "end" => "End".to_owned(),
        "ins" | "insert" => "Insert".to_owned(),
        "capslock" => "Caps Lock".to_owned(),
        "printscreen" | "prtsc" => "Print Screen".to_owned(),
        "contextmenu" | "menu" => "Context Menu".to_owned(),
        "+" => "Plus".to_owned(),
        _ => canonical.to_owned(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyCapTokenIr {
    Keyboard(String),
    Mouse {
        button: MouseButton,
        action_label: Option<String>,
    },
    Wheel {
        direction: WheelDirection,
        action_label: Option<String>,
    },
}

impl KeyCapTokenIr {
    #[must_use]
    pub fn display_label(&self, dialect: KeyDisplayDialect) -> String {
        match self {
            Self::Keyboard(key) => normalize_key_label(key, dialect),
            Self::Mouse {
                button,
                action_label,
            } => match action_label {
                Some(action) => format!("{}: {action}", dialect.mouse_button_label(*button)),
                None => dialect.mouse_button_label(*button),
            },
            Self::Wheel {
                direction,
                action_label,
            } => match action_label {
                Some(action) => format!("{}: {action}", dialect.wheel_direction_label(*direction)),
                None => dialect.wheel_direction_label(*direction).to_owned(),
            },
        }
    }

    #[must_use]
    pub fn a11y_label(&self, dialect: KeyDisplayDialect) -> String {
        match self {
            Self::Keyboard(key) => key_a11y_label(key, dialect),
            Self::Mouse {
                button,
                action_label,
            } => match action_label {
                Some(action) => format!("{} + {action}", dialect.mouse_button_a11y_label(*button)),
                None => dialect.mouse_button_a11y_label(*button),
            },
            Self::Wheel {
                direction,
                action_label,
            } => match action_label {
                Some(action) => {
                    format!(
                        "{} + {action}",
                        dialect.wheel_direction_a11y_label(*direction)
                    )
                }
                None => dialect.wheel_direction_a11y_label(*direction).to_owned(),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ShortcutStepIr {
    pub tokens: Vec<KeyCapTokenIr>,
}

impl ShortcutStepIr {
    #[must_use]
    pub fn from_chord(chord: InputChord) -> Self {
        let mut tokens = Vec::with_capacity(5);
        if chord.ctrl {
            tokens.push(KeyCapTokenIr::Keyboard("Ctrl".to_owned()));
        }
        if chord.alt {
            tokens.push(KeyCapTokenIr::Keyboard("Alt".to_owned()));
        }
        if chord.shift {
            tokens.push(KeyCapTokenIr::Keyboard("Shift".to_owned()));
        }
        if chord.meta {
            tokens.push(KeyCapTokenIr::Keyboard("Meta".to_owned()));
        }
        match chord.key {
            InputKey::Char(ch) => {
                tokens.push(KeyCapTokenIr::Keyboard(ch.to_uppercase().to_string()));
            }
            InputKey::Named(name) => {
                tokens.push(KeyCapTokenIr::Keyboard(name.to_owned()));
            }
            InputKey::Function(num) => {
                tokens.push(KeyCapTokenIr::Keyboard(format!("F{num}")));
            }
            InputKey::Modifier(m) => {
                tokens.push(KeyCapTokenIr::Keyboard(m.label().to_owned()));
            }
            InputKey::Mouse(button) => {
                tokens.push(KeyCapTokenIr::Mouse {
                    button,
                    action_label: None,
                });
            }
            InputKey::Wheel(direction) => {
                tokens.push(KeyCapTokenIr::Wheel {
                    direction,
                    action_label: None,
                });
            }
        }
        Self { tokens }
    }

    #[must_use]
    pub fn plain_text(&self, dialect: KeyDisplayDialect) -> String {
        let sep = if dialect.is_compact() { "" } else { "+" };
        let parts: Vec<String> = self
            .tokens
            .iter()
            .map(|t| t.display_label(dialect))
            .collect();
        parts.join(sep)
    }

    #[must_use]
    pub fn a11y_label(&self, dialect: KeyDisplayDialect) -> String {
        let parts: Vec<String> = self.tokens.iter().map(|t| t.a11y_label(dialect)).collect();
        parts.join(" + ")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ShortcutBranchIr {
    pub steps: Vec<ShortcutStepIr>,
}

impl ShortcutBranchIr {
    #[must_use]
    pub fn from_sequence(sequence: &InputSequence) -> Self {
        let steps = sequence
            .steps()
            .iter()
            .copied()
            .map(ShortcutStepIr::from_chord)
            .collect();
        Self { steps }
    }

    #[must_use]
    pub fn plain_text(&self, dialect: KeyDisplayDialect) -> String {
        let parts: Vec<String> = self.steps.iter().map(|s| s.plain_text(dialect)).collect();
        parts.join(", ")
    }

    #[must_use]
    pub fn a11y_label(&self, dialect: KeyDisplayDialect) -> String {
        let parts: Vec<String> = self.steps.iter().map(|s| s.a11y_label(dialect)).collect();
        parts.join(", then ")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ShortcutDisplaySpec {
    pub branches: Vec<ShortcutBranchIr>,
    pub phase: Option<TriggerPhase>,
}

impl ShortcutDisplaySpec {
    #[must_use]
    pub fn from_branches(branches: Vec<ShortcutBranchIr>, phase: Option<TriggerPhase>) -> Self {
        Self { branches, phase }
    }

    #[must_use]
    pub fn from_chord(chord: InputChord) -> Self {
        Self {
            branches: vec![ShortcutBranchIr {
                steps: vec![ShortcutStepIr::from_chord(chord)],
            }],
            phase: None,
        }
    }

    #[must_use]
    pub fn from_sequence(sequence: &InputSequence) -> Self {
        if sequence.is_empty() {
            return Self::default();
        }
        Self {
            branches: vec![ShortcutBranchIr::from_sequence(sequence)],
            phase: None,
        }
    }

    #[must_use]
    pub fn from_effective_binding(binding: &EffectiveBinding) -> Option<Self> {
        let seq = binding.sequence.as_ref()?;
        if seq.is_empty() {
            return None;
        }
        let phase = (binding.phase != TriggerPhase::Press).then_some(binding.phase);
        Some(Self {
            branches: vec![ShortcutBranchIr::from_sequence(seq)],
            phase,
        })
    }

    #[must_use]
    pub const fn with_phase(mut self, phase: Option<TriggerPhase>) -> Self {
        self.phase = phase;
        self
    }

    #[must_use]
    pub fn primary_only(&self) -> Self {
        Self {
            branches: self.branches.first().cloned().into_iter().collect(),
            phase: self.phase,
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.branches.is_empty() || self.branches.iter().all(|b| b.steps.is_empty())
    }

    #[must_use]
    pub const fn non_default_phase_badge(&self) -> Option<&'static str> {
        match self.phase {
            None | Some(TriggerPhase::Press) => None,
            Some(TriggerPhase::PressRepeat) => Some("Repeat"),
            Some(TriggerPhase::Release) => Some("Release"),
            Some(TriggerPhase::Click) => Some("Click"),
            Some(TriggerPhase::DoubleTap) => Some("DoubleTap"),
            Some(TriggerPhase::Hold) => Some("Hold"),
            Some(TriggerPhase::Drag(DragDirection::Any)) => Some("Drag"),
            Some(TriggerPhase::Drag(DragDirection::Horizontal)) => Some("Drag H"),
            Some(TriggerPhase::Drag(DragDirection::Vertical)) => Some("Drag V"),
            Some(TriggerPhase::Drag(DragDirection::Left)) => Some("Drag Left"),
            Some(TriggerPhase::Drag(DragDirection::Right)) => Some("Drag Right"),
            Some(TriggerPhase::Drag(DragDirection::Up)) => Some("Drag Up"),
            Some(TriggerPhase::Drag(DragDirection::Down)) => Some("Drag Down"),
        }
    }

    #[must_use]
    pub const fn phase_a11y_label(&self) -> Option<&'static str> {
        match self.phase {
            None | Some(TriggerPhase::Press) => None,
            Some(TriggerPhase::PressRepeat) => Some("Repeat"),
            Some(TriggerPhase::Release) => Some("Release"),
            Some(TriggerPhase::Click) => Some("Click"),
            Some(TriggerPhase::DoubleTap) => Some("Double Tap"),
            Some(TriggerPhase::Hold) => Some("Hold"),
            Some(TriggerPhase::Drag(DragDirection::Any)) => Some("Drag"),
            Some(TriggerPhase::Drag(DragDirection::Horizontal)) => Some("Horizontal Drag"),
            Some(TriggerPhase::Drag(DragDirection::Vertical)) => Some("Vertical Drag"),
            Some(TriggerPhase::Drag(DragDirection::Left)) => Some("Drag Left"),
            Some(TriggerPhase::Drag(DragDirection::Right)) => Some("Drag Right"),
            Some(TriggerPhase::Drag(DragDirection::Up)) => Some("Drag Up"),
            Some(TriggerPhase::Drag(DragDirection::Down)) => Some("Drag Down"),
        }
    }

    #[must_use]
    pub fn plain_text(&self, dialect: KeyDisplayDialect) -> String {
        if self.is_empty() {
            return String::new();
        }
        let branch_texts: Vec<String> = self
            .branches
            .iter()
            .map(|b| b.plain_text(dialect))
            .collect();
        let joined = branch_texts.join(" / ");
        match self.non_default_phase_badge() {
            Some(badge) => format!("{joined} ({badge})"),
            None => joined,
        }
    }

    #[must_use]
    pub fn a11y_label(&self, dialect: KeyDisplayDialect) -> String {
        if self.is_empty() {
            return String::new();
        }
        let branch_texts: Vec<String> = self
            .branches
            .iter()
            .map(|b| b.a11y_label(dialect))
            .collect();
        let joined = branch_texts.join(" or ");
        match self.phase_a11y_label() {
            Some(phase) => format!("{joined} ({phase})"),
            None => joined,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShortcutParseError {
    Empty,
    TooLong { len: usize, max: usize },
    EmptyBranch,
    EmptyStep,
    EmptyToken,
    EmptyActionLabel,
    InvalidToken(String),
}

impl fmt::Display for ShortcutParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("shortcut string is empty"),
            Self::TooLong { len, max } => {
                write!(f, "shortcut string length {len} exceeds maximum {max}")
            }
            Self::EmptyBranch => f.write_str("shortcut branch is empty"),
            Self::EmptyStep => f.write_str("shortcut sequence step is empty"),
            Self::EmptyToken => f.write_str("shortcut key token is empty"),
            Self::EmptyActionLabel => f.write_str("mouse or wheel action label is empty"),
            Self::InvalidToken(tok) => write!(f, "invalid shortcut key token: {tok}"),
        }
    }
}

impl std::error::Error for ShortcutParseError {}

pub fn parse_shortcut_str(raw: &str) -> Result<ShortcutDisplaySpec, ShortcutParseError> {
    if raw.len() > MAX_SHORTCUT_STR_BYTES {
        return Err(ShortcutParseError::TooLong {
            len: raw.len(),
            max: MAX_SHORTCUT_STR_BYTES,
        });
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ShortcutParseError::Empty);
    }

    let raw_branches: Vec<&str> = trimmed.split(" / ").collect();
    let mut branches = Vec::with_capacity(raw_branches.len());

    for raw_branch in raw_branches {
        let branch_str = raw_branch.trim();
        if branch_str.is_empty() {
            return Err(ShortcutParseError::EmptyBranch);
        }
        let step_strs = split_sequence_steps(branch_str)?;
        let mut steps = Vec::with_capacity(step_strs.len());
        for step_str in step_strs {
            let tokens = parse_step_tokens(step_str)?;
            steps.push(ShortcutStepIr { tokens });
        }
        branches.push(ShortcutBranchIr { steps });
    }

    Ok(ShortcutDisplaySpec {
        branches,
        phase: None,
    })
}

fn split_sequence_steps(branch: &str) -> Result<Vec<&str>, ShortcutParseError> {
    let mut steps = Vec::new();
    let mut start = 0usize;
    let bytes = branch.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b',' {
            let preceded_by_plus = i > 0 && bytes[..i].ends_with(b"+");
            let rest_empty = branch.get(i + 1..).unwrap_or("").trim().is_empty();
            if preceded_by_plus && rest_empty {
                i += 1;
                continue;
            }
            if !preceded_by_plus {
                let piece = branch.get(start..i).unwrap_or("").trim();
                if piece.is_empty() {
                    return Err(ShortcutParseError::EmptyStep);
                }
                steps.push(piece);
                start = i + 1;
            }
        }
        i += 1;
    }
    let tail = branch.get(start..).unwrap_or("").trim();
    if tail.is_empty() {
        return Err(ShortcutParseError::EmptyStep);
    }
    steps.push(tail);
    Ok(steps)
}

fn parse_step_tokens(step: &str) -> Result<Vec<KeyCapTokenIr>, ShortcutParseError> {
    let trimmed = step.trim();
    if trimmed.is_empty() {
        return Err(ShortcutParseError::EmptyStep);
    }
    if trimmed == "+" {
        return Ok(vec![KeyCapTokenIr::Keyboard("+".to_owned())]);
    }

    let mut raw_tokens: Vec<&str> = Vec::new();
    let mut rest = trimmed;

    loop {
        if rest == "+" {
            raw_tokens.push("+");
            break;
        }
        if let Some((raw_head, raw_tail)) = rest.split_once('+') {
            let head = raw_head.trim();
            if head.is_empty() {
                return Err(ShortcutParseError::EmptyToken);
            }
            raw_tokens.push(head);
            rest = raw_tail.trim_start();
            if rest.is_empty() {
                return Err(ShortcutParseError::EmptyToken);
            }
        } else {
            let tail = rest.trim();
            if tail.is_empty() {
                return Err(ShortcutParseError::EmptyToken);
            }
            raw_tokens.push(tail);
            break;
        }
    }

    let mut tokens = Vec::with_capacity(raw_tokens.len());
    for raw_tok in raw_tokens {
        tokens.push(parse_single_token(raw_tok)?);
    }
    Ok(tokens)
}

fn parse_single_token(raw: &str) -> Result<KeyCapTokenIr, ShortcutParseError> {
    let tok = raw.trim();
    if tok.is_empty() {
        return Err(ShortcutParseError::EmptyToken);
    }
    if tok.chars().any(char::is_control) {
        return Err(ShortcutParseError::InvalidToken(tok.to_owned()));
    }

    let (head, action_label) = match tok.split_once(':') {
        Some((prefix, action)) if is_mouse_or_wheel_prefix(prefix) => {
            let action_trimmed = action.trim();
            if action_trimmed.is_empty() {
                return Err(ShortcutParseError::EmptyActionLabel);
            }
            if action_trimmed.chars().count() > MAX_UNKNOWN_KEY_CHARS {
                return Err(ShortcutParseError::InvalidToken(tok.to_owned()));
            }
            (prefix, Some(action_trimmed.to_owned()))
        }
        _ => (tok, None),
    };

    match head.to_ascii_lowercase().as_str() {
        "mouse-left" | "mouseleft" | "left click" | "left-click" => {
            return Ok(KeyCapTokenIr::Mouse {
                button: MouseButton::Left,
                action_label,
            });
        }
        "mouse-right" | "mouseright" | "right click" | "right-click" => {
            return Ok(KeyCapTokenIr::Mouse {
                button: MouseButton::Right,
                action_label,
            });
        }
        "mouse-middle" | "mousemiddle" | "middle click" | "middle-click" => {
            return Ok(KeyCapTokenIr::Mouse {
                button: MouseButton::Middle,
                action_label,
            });
        }
        "mouse-back" | "mouse-x1" | "mousex1" => {
            return Ok(KeyCapTokenIr::Mouse {
                button: MouseButton::X1,
                action_label,
            });
        }
        "mouse-forward" | "mouse-x2" | "mousex2" => {
            return Ok(KeyCapTokenIr::Mouse {
                button: MouseButton::X2,
                action_label,
            });
        }
        "wheel-up" | "wheelup" => {
            return Ok(KeyCapTokenIr::Wheel {
                direction: WheelDirection::Up,
                action_label,
            });
        }
        "wheel-down" | "wheeldown" => {
            return Ok(KeyCapTokenIr::Wheel {
                direction: WheelDirection::Down,
                action_label,
            });
        }
        "wheel-left" | "wheelleft" => {
            return Ok(KeyCapTokenIr::Wheel {
                direction: WheelDirection::Left,
                action_label,
            });
        }
        "wheel-right" | "wheelright" => {
            return Ok(KeyCapTokenIr::Wheel {
                direction: WheelDirection::Right,
                action_label,
            });
        }
        _ => {}
    }

    if let Some(canonical) = canonical_keyboard_token(tok) {
        return Ok(KeyCapTokenIr::Keyboard(canonical));
    }

    let char_count = tok.chars().count();
    if char_count <= MAX_UNKNOWN_KEY_CHARS
        && tok
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Ok(KeyCapTokenIr::Keyboard(normalize_key_label(
            tok,
            KeyDisplayDialect::Windows,
        )));
    }

    Err(ShortcutParseError::InvalidToken(tok.to_owned()))
}

fn is_mouse_or_wheel_prefix(prefix: &str) -> bool {
    matches!(
        prefix.trim().to_ascii_lowercase().as_str(),
        "mouse-left"
            | "mouseleft"
            | "left click"
            | "left-click"
            | "mouse-right"
            | "mouseright"
            | "right click"
            | "right-click"
            | "mouse-middle"
            | "mousemiddle"
            | "middle click"
            | "middle-click"
            | "mouse-back"
            | "mouse-x1"
            | "mousex1"
            | "mouse-forward"
            | "mouse-x2"
            | "mousex2"
            | "wheel-up"
            | "wheelup"
            | "wheel-down"
            | "wheeldown"
            | "wheel-left"
            | "wheelleft"
            | "wheel-right"
            | "wheelright"
    )
}

fn canonical_keyboard_token(tok: &str) -> Option<String> {
    let lower = tok.to_ascii_lowercase();
    let canonical = match lower.as_str() {
        "ctrl" | "control" => "Ctrl",
        "alt" | "option" | "opt" => "Alt",
        "shift" => "Shift",
        "meta" | "win" | "windows" | "super" | "cmd" | "command" => "Meta",
        "esc" | "escape" => "Escape",
        "enter" | "return" => "Enter",
        "space" => "Space",
        "tab" => "Tab",
        "backspace" => "Backspace",
        "del" | "delete" => "Delete",
        "ins" | "insert" => "Insert",
        "arrowup" | "up" => "ArrowUp",
        "arrowdown" | "down" => "ArrowDown",
        "arrowleft" | "left" => "ArrowLeft",
        "arrowright" | "right" => "ArrowRight",
        "pageup" | "pgup" => "PageUp",
        "pagedown" | "pgdn" => "PageDown",
        "home" => "Home",
        "end" => "End",
        "capslock" => "CapsLock",
        "printscreen" | "prtsc" => "PrintScreen",
        "contextmenu" | "menu" => "ContextMenu",
        _ => {
            if let Some(fnum) = is_function_key_str(&lower) {
                return Some(format!("F{fnum}"));
            }
            if tok.chars().count() == 1 {
                return Some(tok.to_uppercase());
            }
            return None;
        }
    };
    Some(canonical.to_owned())
}

fn is_function_key_str(lower: &str) -> Option<u8> {
    let rest = lower.strip_prefix('f')?;
    if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let num: u8 = rest.parse().ok()?;
    (1..=24).contains(&num).then_some(num)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialect_eliminates_meta_vs_win_split() {
        let chord = InputChord::character('p').with_ctrl().with_meta();
        let spec = ShortcutDisplaySpec::from_chord(chord);
        assert_eq!(spec.plain_text(KeyDisplayDialect::Windows), "Ctrl+Win+P");
        assert_eq!(spec.plain_text(KeyDisplayDialect::Linux), "Ctrl+Super+P");
        assert_eq!(spec.plain_text(KeyDisplayDialect::MacOs), "Ctrl+Cmd+P");
        assert_eq!(spec.plain_text(KeyDisplayDialect::CompactSymbols), "⌃⌘P");
    }

    #[test]
    fn parse_shortcut_handles_plus_sequence_branches_and_mouse() {
        let plus = parse_shortcut_str("Ctrl++").expect("Ctrl++");
        assert_eq!(plus.plain_text(KeyDisplayDialect::Windows), "Ctrl++");

        let seq = parse_shortcut_str("Ctrl+K, Ctrl+S").expect("sequence");
        assert_eq!(seq.branches[0].steps.len(), 2);
        assert_eq!(
            seq.a11y_label(KeyDisplayDialect::Windows),
            "Control + K, then Control + S"
        );

        let branches = parse_shortcut_str("Enter / Space").expect("branches");
        assert_eq!(branches.branches.len(), 2);
        assert_eq!(
            branches.plain_text(KeyDisplayDialect::CompactSymbols),
            "↵ / ␣"
        );

        let drag = parse_shortcut_str("mouse-left:Drag")
            .expect("mouse")
            .with_phase(Some(TriggerPhase::Hold));
        assert_eq!(
            drag.a11y_label(KeyDisplayDialect::Windows),
            "Left Mouse Button + Drag (Hold)"
        );
    }

    #[test]
    fn parse_shortcut_rejects_invalid_inputs_without_panic() {
        assert_eq!(parse_shortcut_str(""), Err(ShortcutParseError::Empty));
        assert_eq!(
            parse_shortcut_str("Ctrl+"),
            Err(ShortcutParseError::EmptyToken)
        );
        assert_eq!(
            parse_shortcut_str("mouse-left:"),
            Err(ShortcutParseError::EmptyActionLabel)
        );
        assert!(matches!(
            parse_shortcut_str(&"a".repeat(600)),
            Err(ShortcutParseError::TooLong { .. })
        ));
    }

    #[test]
    fn parse_shortcut_supports_mouse_click_aliases_as_vector_mouse_tokens() {
        let spec = parse_shortcut_str("Alt+Left Click").expect("Alt+Left Click");
        assert_eq!(spec.branches.len(), 1);
        assert_eq!(spec.branches[0].steps.len(), 1);
        assert_eq!(
            spec.branches[0].steps[0].tokens,
            vec![
                KeyCapTokenIr::Keyboard("Alt".to_owned()),
                KeyCapTokenIr::Mouse {
                    button: MouseButton::Left,
                    action_label: None,
                },
            ]
        );
    }
}
