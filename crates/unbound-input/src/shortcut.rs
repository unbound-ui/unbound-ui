//! 统一跨设备快捷键引擎、N 步和弦序列与全维度触发时机状态机。
//!
//! 本模块实现 `ADR-0046` 定义的输入层核心能力：
//! * **统一输入源（[`InputKey`] / [`InputChord`]）**：将键盘全按键（含独立修饰键）、
//!   鼠标全按键（左/右/中/侧键/扩展键）与滚轮方向（上下左右）收敛为统一和弦；
//! * **N 步有序序列（[`InputSequence`]）**：基于 `SmallVec<[InputChord; 4]>`，单步零堆分配，
//!   支持多步序列超时回退与 `Esc` 立即退出挂起态；
//! * **全维度触发时机（[`TriggerPhase`]）**：支持 `Press`、`PressRepeat`、`Release`、
//!   `Click`、`DoubleTap`、`Hold` 与 `Drag`（含可选方向约束）7 种触发时机，
//!   遵循“无竞争 0ms 零延迟，有竞争按时间窗/位移阈值确定性仲裁”。

#![forbid(unsafe_op_in_unsafe_fn)]

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use smallvec::{SmallVec, smallvec};
use unbound_math::Vec2;

use crate::keymap::{KeyChord, KeyName};
use crate::pointer::PointerButton;

/// 独立修饰键（可单独作为触发按键）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModifierKey {
    /// Ctrl / Control 键。
    Ctrl,
    /// Shift 键。
    Shift,
    /// Alt / Option 键。
    Alt,
    /// Windows / Super / Command 键。
    Meta,
}

impl ModifierKey {
    /// 返回修饰键的标准英文名称。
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

/// 跨设备统一鼠标按键（覆盖左/右/中/侧键与扩展键）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MouseButton {
    /// 鼠标左键。
    Left,
    /// 鼠标右键。
    Right,
    /// 鼠标中键。
    Middle,
    /// 鼠标后退侧键（X1 / Back）。
    X1,
    /// 鼠标前进侧键（X2 / Forward）。
    X2,
    /// 其他扩展鼠标按键编号。
    Other(u16),
}

impl MouseButton {
    /// 返回鼠标按键的可读标签。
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

/// 滚轮方向。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WheelDirection {
    /// 向上滚动。
    Up,
    /// 向下滚动。
    Down,
    /// 向左滚动。
    Left,
    /// 向右滚动。
    Right,
}

impl WheelDirection {
    /// 返回滚轮方向的可读标签。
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

/// 统一输入键位（覆盖键盘、独立修饰键、鼠标全按键与滚轮方向）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum InputKey {
    /// 键盘字符键（建议小写规范化）。
    Char(char),
    /// 键盘具名按键（如 `"Enter"`、`"Escape"`、`"ArrowLeft"`）。
    Named(&'static str),
    /// 键盘功能键（`F1`..`F24`）。
    Function(u8),
    /// 独立修饰键自身触发（例如单独点按或双击 `Shift`）。
    Modifier(ModifierKey),
    /// 鼠标按键。
    Mouse(MouseButton),
    /// 滚轮方向。
    Wheel(WheelDirection),
}

impl InputKey {
    /// 构造字符键。
    #[must_use]
    pub const fn char(ch: char) -> Self {
        Self::Char(ch)
    }

    /// 构造具名按键。
    #[must_use]
    pub const fn named(name: &'static str) -> Self {
        Self::Named(name)
    }

    /// 构造功能键。
    #[must_use]
    pub const fn function(num: u8) -> Self {
        Self::Function(num)
    }

    /// 构造独立修饰键。
    #[must_use]
    pub const fn modifier(modifier: ModifierKey) -> Self {
        Self::Modifier(modifier)
    }

    /// 构造鼠标按键。
    #[must_use]
    pub const fn mouse(button: MouseButton) -> Self {
        Self::Mouse(button)
    }

    /// 构造滚轮方向键。
    #[must_use]
    pub const fn wheel(dir: WheelDirection) -> Self {
        Self::Wheel(dir)
    }

    /// 是否为 `Escape` 键。
    #[must_use]
    pub fn is_escape(self) -> bool {
        matches!(self, Self::Named("Escape"))
    }

    /// 是否为无修饰键时的鼠标左键。
    #[must_use]
    pub const fn is_mouse_left(self) -> bool {
        matches!(self, Self::Mouse(MouseButton::Left))
    }

    /// 是否为键盘类型输入。
    #[must_use]
    pub const fn is_keyboard(self) -> bool {
        matches!(
            self,
            Self::Char(_) | Self::Named(_) | Self::Function(_) | Self::Modifier(_)
        )
    }

    /// 是否为鼠标或滚轮类型输入。
    #[must_use]
    pub const fn is_pointer_or_wheel(self) -> bool {
        matches!(self, Self::Mouse(_) | Self::Wheel(_))
    }

    /// 规范化输入键位（ASCII 字符键统一转为小写，确保大小写等价匹配）。
    #[must_use]
    pub const fn normalized(self) -> Self {
        match self {
            Self::Char(ch) => Self::Char(ch.to_ascii_lowercase()),
            other => other,
        }
    }

    /// 返回输入键位的可读标签。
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

/// 将已知标准具名按键映射为静态字符串，未知键名回退为 `"Unidentified"` 或静态驻留。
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

/// 跨设备统一输入和弦（按键/鼠标/滚轮 + 修饰键状态）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InputChord {
    /// 主输入键位。
    pub key: InputKey,
    /// `Ctrl` 修饰键。
    pub ctrl: bool,
    /// `Shift` 修饰键。
    pub shift: bool,
    /// `Alt` / `Option` 修饰键。
    pub alt: bool,
    /// `Meta` / `Super` / `Command` 修饰键。
    pub meta: bool,
}

impl InputChord {
    /// 创建不带修饰键的统一和弦。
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

    /// 不带修饰键的字符和弦。
    #[must_use]
    pub const fn character(ch: char) -> Self {
        Self::new(InputKey::Char(ch))
    }

    /// 不带修饰键的具名按键和弦。
    #[must_use]
    pub const fn named(name: &'static str) -> Self {
        Self::new(InputKey::Named(name))
    }

    /// 不带修饰键的功能键和弦。
    #[must_use]
    pub const fn function(num: u8) -> Self {
        Self::new(InputKey::Function(num))
    }

    /// 独立修饰键自身和弦。
    #[must_use]
    pub const fn modifier(modifier: ModifierKey) -> Self {
        Self::new(InputKey::Modifier(modifier))
    }

    /// 鼠标按键和弦。
    #[must_use]
    pub const fn mouse(button: MouseButton) -> Self {
        Self::new(InputKey::Mouse(button))
    }

    /// 滚轮方向和弦。
    #[must_use]
    pub const fn wheel(dir: WheelDirection) -> Self {
        Self::new(InputKey::Wheel(dir))
    }

    /// 附加 `Ctrl` 修饰键。
    #[must_use]
    pub const fn with_ctrl(mut self) -> Self {
        self.ctrl = true;
        self
    }

    /// 附加 `Shift` 修饰键。
    #[must_use]
    pub const fn with_shift(mut self) -> Self {
        self.shift = true;
        self
    }

    /// 附加 `Alt` 修饰键。
    #[must_use]
    pub const fn with_alt(mut self) -> Self {
        self.alt = true;
        self
    }

    /// 附加 `Meta` 修饰键。
    #[must_use]
    pub const fn with_meta(mut self) -> Self {
        self.meta = true;
        self
    }

    /// 是否未按下任何修饰键。
    #[must_use]
    pub const fn has_no_modifiers(self) -> bool {
        !self.ctrl && !self.shift && !self.alt && !self.meta
    }

    /// 是否仅包含 `Shift`（或无修饰键），用于文本编辑区裸字符隔离判断。
    #[must_use]
    pub const fn is_plain_or_shift_only(self) -> bool {
        !self.ctrl && !self.alt && !self.meta
    }

    /// 规范化统一和弦：
    /// 1. 将 ASCII 字符主键统一转为小写（消除 Shift / CapsLock 造成的大小写漂移）；
    /// 2. 当主键为独立修饰键 [`InputKey::Modifier`] 时，清除与主键自身重叠的修饰标志位，
    ///    保留其余同时按下的异类修饰键（例如 `Ctrl+Shift` 中以 `Shift` 为主键时保留 `ctrl: true`）。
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

    /// 格式化为人类可读的快捷键文本（例如 `Ctrl+Shift+P`）。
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

/// N 步有序和弦序列（单步零堆分配，最多 4 步内联存储，超出自动溢出至堆）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct InputSequence(pub SmallVec<[InputChord; 4]>);

impl InputSequence {
    /// 创建单步和弦序列（零堆分配）。
    #[must_use]
    pub fn single(chord: InputChord) -> Self {
        Self(smallvec![chord])
    }

    /// 从任意长度和弦迭代器构建序列。
    #[must_use]
    pub fn from_chords(chords: impl IntoIterator<Item = InputChord>) -> Self {
        Self(chords.into_iter().collect())
    }

    /// 返回序列中的和弦切片。
    #[must_use]
    pub fn steps(&self) -> &[InputChord] {
        &self.0
    }

    /// 序列步数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// 序列是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// 返回首步和弦。
    #[must_use]
    pub fn first(&self) -> Option<InputChord> {
        self.0.first().copied()
    }

    /// 是否为多步序列（步数 >= 2）。
    #[must_use]
    pub fn is_multi_step(&self) -> bool {
        self.0.len() > 1
    }

    /// 返回所有步骤均已规范化的和弦序列副本。
    #[must_use]
    pub fn normalized(&self) -> Self {
        Self(self.0.iter().copied().map(InputChord::normalized).collect())
    }

    /// 格式化为序列文本（例如 `Ctrl+K, Ctrl+M`）。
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

/// 拖拽方向约束。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DragDirection {
    /// 任意方向。
    #[default]
    Any,
    /// 仅水平方向（左或右）。
    Horizontal,
    /// 仅垂直方向（上或下）。
    Vertical,
    /// 向左拖拽。
    Left,
    /// 向右拖拽。
    Right,
    /// 向上拖拽。
    Up,
    /// 向下拖拽。
    Down,
}

impl DragDirection {
    /// 判断位移向量是否符合该方向约束。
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

    /// 返回方向约束特异度（单向 `2` > 轴向 `1` > 任意 `0`），用于确定性仲裁优先级。
    #[must_use]
    pub const fn specificity(self) -> u8 {
        match self {
            Self::Left | Self::Right | Self::Up | Self::Down => 2,
            Self::Horizontal | Self::Vertical => 1,
            Self::Any => 0,
        }
    }

    /// 返回方向标签。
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

/// 全维度触发时机（7 种生命周期阶段）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TriggerPhase {
    /// 按下瞬间立即触发（无竞争阶段时 0ms 零延迟）。
    #[default]
    Press,
    /// 按下时触发，且在系统/合成连发期间持续触发。
    PressRepeat,
    /// 弹起时触发。
    Release,
    /// 位移阈值内按下并弹起触发。
    Click,
    /// 时间窗内连续两次按压/点按触发。
    DoubleTap,
    /// 按住超过长按阈值触发。
    Hold,
    /// 按下并移动超过拖拽阈值触发，支持方向约束。
    Drag(DragDirection),
}

impl TriggerPhase {
    /// 返回触发时机的可读名称。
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

    /// 判断两个触发时机在同一和弦与同一上下文下是否属于互斥硬冲突。
    ///
    /// * 同阶段一定互斥；
    /// * `Press` 与 `PressRepeat` 互斥（语义重叠）；
    /// * `Press` 与 `Click` / `DoubleTap` / `Hold` / `Drag` 属于阶段竞争但可按需消歧，
    ///   其中 `Click` + `Hold` + `Drag` + `DoubleTap` 互相之间可互补共存。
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

    /// 判断两个触发时机是否属于需要时间窗/位移阈值仲裁的竞争阶段。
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

/// 触发时机仲裁阈值配置。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TriggerConfig {
    /// 多步序列等待时间窗（秒）。
    pub sequence_window: f64,
    /// 双击两次按压最大间隔（秒）。
    pub double_tap_window: f64,
    /// 长按触发阈值（秒）。
    pub hold_threshold: f64,
    /// 单击允许的最大位移（逻辑像素）。
    pub click_slop: f32,
    /// 双击两次按压允许的最大位移（逻辑像素）。
    pub double_tap_slop: f32,
    /// 开始拖拽的最小位移阈值（逻辑像素）。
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

/// 单条统一快捷键绑定定义。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutBinding<A> {
    /// 有序和弦序列（支持 1 步及 N 步）。
    pub sequence: InputSequence,
    /// 触发时机。
    pub phase: TriggerPhase,
    /// 所属快捷键上下文；`None` 表示全局。
    pub context: Option<String>,
    /// 绑定的动作或命令标识。
    pub action: A,
}

impl<A> ShortcutBinding<A> {
    /// 构造单步按下绑定。
    #[must_use]
    pub fn press(chord: InputChord, context: Option<&str>, action: A) -> Self {
        Self {
            sequence: InputSequence::single(chord),
            phase: TriggerPhase::Press,
            context: context.map(str::to_owned),
            action,
        }
    }

    /// 构造指定触发时机与序列的绑定。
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

/// 喂入状态机的合成或真实输入事件。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ShortcutInputEvent {
    /// 按键或鼠标按键按下。
    Press {
        chord: InputChord,
        position: Vec2,
        now: f64,
    },
    /// 按键连发（系统重复事件）。
    Repeat {
        chord: InputChord,
        position: Vec2,
        now: f64,
    },
    /// 按键或鼠标按键弹起。
    Release {
        chord: InputChord,
        position: Vec2,
        now: f64,
    },
    /// 指针移动。
    Move { position: Vec2, now: f64 },
    /// 滚轮滚动（瞬时脉冲事件）。
    Wheel {
        chord: InputChord,
        position: Vec2,
        now: f64,
    },
    /// 虚拟时钟推进（用于驱动 `Hold`、`DoubleTap` 等超时仲裁）。
    Tick { now: f64 },
}

/// 状态机输出的一次命中结果。
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutMatch<A> {
    /// 命中的动作标识。
    pub action: A,
    /// 实际触发的阶段。
    pub phase: TriggerPhase,
    /// 触发来源和弦（多步序列为最后一步和弦）。
    pub chord: InputChord,
    /// 命中的上下文（`None` 表示全局）。
    pub context: Option<String>,
}

/// 挂起中的多步序列状态。
#[derive(Clone, Debug, PartialEq)]
struct PendingSequenceState {
    steps: SmallVec<[InputChord; 4]>,
    started: f64,
}

/// 正在按住中的按键/鼠标按键状态。
#[derive(Clone, Debug)]
struct ActivePressState<A> {
    chord: InputChord,
    down_pos: Vec2,
    down_time: f64,
    /// 是否已触发 `Hold` 或 `Drag` 消费，防止松开时再误发 `Click`。
    consumed_by_hold_or_drag: bool,
    /// 按住期间指针是否曾离开 `click_slop` 范围（防止拖出再拖回原点误触发 `Click`）。
    exceeded_click_slop: bool,
    /// `Press` 是否已被延后等待竞争阶段仲裁。
    deferred_press: Option<ResolvedBinding<A>>,
    /// 是否处于连发状态。
    has_repeat: Option<ResolvedBinding<A>>,
    /// 候选 `Hold` 绑定。
    hold_candidate: Option<ResolvedBinding<A>>,
    /// 候选 `Drag` 绑定集合（允许不同方向）。
    drag_candidates: Vec<(DragDirection, ResolvedBinding<A>)>,
    /// 候选 `Click` 绑定。
    click_candidate: Option<ResolvedBinding<A>>,
    /// 候选 `Release` 绑定。
    release_candidate: Option<ResolvedBinding<A>>,
    /// 是否同时存在 `DoubleTap` 竞争。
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

/// 待确认的单击（等待双击时间窗结束）或延后的按下。
#[derive(Clone, Debug)]
struct PendingTapState<A> {
    chord: InputChord,
    pos: Vec2,
    down_time: f64,
    deferred_click: Option<ResolvedBinding<A>>,
    deferred_press: Option<ResolvedBinding<A>>,
}

/// 统一跨设备快捷键匹配与触发时机仲裁引擎。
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
    /// 创建默认配置的新快捷键引擎。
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

    /// 使用自定义阈值配置创建引擎。
    #[must_use]
    pub fn with_config(mut self, config: TriggerConfig) -> Self {
        self.config = config;
        self
    }

    /// 获取当前阈值配置。
    #[must_use]
    pub const fn config(&self) -> TriggerConfig {
        self.config
    }

    /// 添加一条绑定。
    pub fn bind(&mut self, binding: ShortcutBinding<A>) {
        self.bindings.push(binding);
    }

    /// 校验单条快捷键绑定是否符合焦点保留键护栏。
    pub fn validate_binding(
        binding: &ShortcutBinding<A>,
        exemption: Option<crate::commands::FocusKeyExemption>,
    ) -> Result<(), crate::commands::ReservedFocusKeyError> {
        crate::commands::check_reserved_focus_key(&binding.sequence, exemption)
    }

    /// 经过焦点保留键护栏校验后添加一条绑定；命中硬拦截时返回 `Err` 且不写入引擎。
    pub fn try_bind(
        &mut self,
        binding: ShortcutBinding<A>,
        exemption: Option<crate::commands::FocusKeyExemption>,
    ) -> Result<(), crate::commands::ReservedFocusKeyError> {
        Self::validate_binding(&binding, exemption)?;
        self.bindings.push(binding);
        Ok(())
    }

    /// 批量替换全部绑定。
    pub fn set_bindings(&mut self, bindings: Vec<ShortcutBinding<A>>) {
        self.bindings = bindings;
        self.clear_transient();
    }

    /// 返回当前所有绑定切片。
    #[must_use]
    pub fn bindings(&self) -> &[ShortcutBinding<A>] {
        &self.bindings
    }

    /// 若当前正处于多步序列挂起态，返回已按下的前缀和弦切片。
    #[must_use]
    pub fn pending_sequence(&self) -> Option<&[InputChord]> {
        self.pending_sequence.as_ref().map(|p| p.steps.as_slice())
    }

    /// 清除所有挂起状态（序列前缀、长按、双击等待），例如焦点切换或窗口失焦时调用。
    pub fn clear_transient(&mut self) {
        self.pending_sequence = None;
        self.active_press = None;
        self.pending_tap = None;
    }

    /// 仅清除挂起中的多步序列。
    pub fn clear_pending_sequence(&mut self) {
        self.pending_sequence = None;
    }

    /// 处理一条输入事件并按当前上下文栈（由外到内传入，例如 `&["Window", "Pane", "TextInput"]`）
    /// 返回所有被触发的命令列表。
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

    /// 刷新超时状态：序列超时、双击等待超时、长按阈值到达。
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
            // 指针位移超出点击容差后已进入拖拽交互，必须撤销长按候选，
            // 防止拖拽后按住不动达到 hold_threshold 时误触发 Hold。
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
        // 挂起序列状态下按下无修饰 Esc：立即退出挂起态并消费本次按键。
        if self.pending_sequence.is_some() && chord.key.is_escape() && chord.has_no_modifiers() {
            self.pending_sequence = None;
            return;
        }

        // 先检查是否接续或完成多步序列。
        if self.try_advance_sequence(chord, context_stack, now, out) {
            return;
        }

        if !position.x.is_finite() || !position.y.is_finite() {
            return;
        }

        // 检查是否命中同一和弦的 DoubleTap 等待窗口。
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
                // 不同键或超出位移阈值，先冲刷上一个挂起 tap。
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
            // 若无单步绑定，检查是否可开启多步序列。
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

        // Press 与 PressRepeat 语义互斥：按 (上下文深度, 注册顺序) 确定性仲裁，绝不同时双发。
        if let (Some(pb), Some(rb)) = (&press_b, &repeat_b) {
            if (rb.priority_rank, rb.registration_idx) > (pb.priority_rank, pb.registration_idx) {
                press_b = None;
            } else {
                repeat_b = None;
            }
        }

        // 拖拽候选按 (上下文深度降序, 方向特异度降序, 注册顺序降序) 确定性排序，
        // 防止外层或后注册的宽泛 Drag(Any) 抢占内层/定向拖拽绑定。
        drag_candidates.sort_by_key(|(dir, binding)| {
            core::cmp::Reverse((
                binding.priority_rank,
                dir.specificity(),
                binding.registration_idx,
            ))
        });

        // 判断 Press 是否存在竞争阶段（Click / DoubleTap / Hold / Drag）。
        let press_has_competition =
            click_b.is_some() || has_double_tap || hold_b.is_some() || !drag_candidates.is_empty();

        let deferred_press = if let Some(pb) = press_b {
            if press_has_competition {
                Some(pb)
            } else {
                // 无竞争阶段：0ms 零延迟立即触发！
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
            // 释放的是其他键（例如先松修饰键），保留主键的 active_press。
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
            // 需要等待 DoubleTap 时间窗结束才能决定是 Click/Press 还是 DoubleTap。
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

    /// 尝试接续或完成多步序列。返回 `true` 表示本次事件已被序列消费。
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

        // 查找完全匹配的绑定（按上下文栈由内向外优先）。
        if let Some(matched) = self.find_exact_sequence(&pending.steps, context_stack) {
            out.push(ShortcutMatch {
                action: matched.action,
                phase: matched.phase,
                chord,
                context: matched.context,
            });
            return true;
        }

        // 查找更长序列的前缀匹配。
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

        // 未命中任何序列，回退让单步逻辑继续尝试。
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

    /// 收集当前上下文栈中匹配单步和弦的所有候选绑定（按内层优先、后注册优先）。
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

    /// 计算上下文匹配优先级：
    /// `None`（全局）返回 `Some(0)`；
    /// 命中 `context_stack[idx]` 返回 `Some(idx + 1)`（越靠内层数值越大，优先级越高）。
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

        // 1. 完整 3 步触发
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

        // 2. Esc 立即退出挂起态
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

        // 3. 序列超时回退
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

        // 无竞争时，Press 在 0ms 立即触发，无需等待 Release 或 Tick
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

        // 1. 拖拽：移动超过 drag_slop 触发 Drag，松开不再触发 Click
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

        // 2. 长按：Tick 越过 hold_threshold 触发 Hold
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

        // 3. 双击：时间窗内连按两次触发 DoubleTap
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

        // 4. 单击：按完一次后超过 double_tap_window 自动冲刷 Click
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

        // 1. 键盘组合键：按 Ctrl+K -> 先松 Ctrl -> 再松 K（此时无 Ctrl 修饰位）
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
        // 先松修饰键 Ctrl 不应误清空主键按压态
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
        // 再松主键 K（修饰位已清空）应按主键匹配并触发 Click（保留原按下和弦），同时清空 active_press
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
        // 后续推进时钟越过 hold_threshold，绝不触发幽灵 Hold
        assert!(
            engine
                .process(ShortcutInputEvent::Tick { now: 1.0 }, &[])
                .is_empty()
        );

        // 2. 鼠标组合键：按 Ctrl+Middle -> 先松 Ctrl -> 再松 Middle（仅绑定 Hold）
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
        // 后续推进时钟越过 hold_threshold，绝不触发幽灵 Hold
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
        // 1. 纯 Press 绑定：Repeat 绝不重复触发 Press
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

        // 2. Press 与 Hold 竞争：Repeat 不触发 Press 且不重置 Hold 计时，越过阈值后准确触发一次 Hold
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
        // 阈值前连发不触发 Press 也不重置计时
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
        // 越过默认 hold_threshold (0.45s) 后触发唯一一次 Hold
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
        // 后续连发与松开不再重复触发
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

        // 3. PressRepeat 绑定：每次 Repeat 持续触发，Release 后停止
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

        // 1. 低于 drag_slop 的微小移动不触发 Drag，松手仍触发 Click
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

        // 2. 反方向拖拽不匹配 DragDirection::Right，也不误触发 Click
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

        // 3. 向右超过 drag_slop 触发 Drag(Right)，并抑制后续 Hold 与 Click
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

        // 1. 清理挂起的多步序列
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

        // 2. 清理活跃按压态（失焦后不再触发幽灵 Hold 或 Release/Click）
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

        // 3. 清理待定连击（失焦后既不超时回落 Click，也不再与下一次点击组成 DoubleTap）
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
        // 仅 Release 立即触发，Click 进入 pending_tap 等待 DoubleTap 窗口
        assert_eq!(rel.len(), 1);
        assert_eq!(rel[0].phase, TriggerPhase::Release);

        engine.clear_transient();
        // 越过 double_tap_window 不再回落 Click
        assert!(
            engine
                .process(ShortcutInputEvent::Tick { now: 3.5 }, &[])
                .is_empty()
        );
        // 紧接着的再次按下不会误触发 DoubleTap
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
        // 拖动超过 click_slop（默认 4px）后按住不动，不应再触发 Hold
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

        // Non-finite press position is ignored without poisoning active_press.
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

        // Valid press + NaN move + valid release still arms pending_tap cleanly.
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
        // Clock rollback must flush the deferred click rather than firing DoubleTap.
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
