//! 快捷键输入框（HotkeyInput / ShortcutRecorder）：捕获组合键并检测冲突。
//!
//! 支持组合键录制、`Escape` 取消录制、`Backspace`/`Delete` 清除绑定与单修饰键拦截。

use accesskit::{Live, Role};
use unbound_a11y::{A11yAction, A11yNode};
use unbound_input::{
    CommandId, ConflictSeverity, CursorKind, EffectiveBinding, HitRegion, InputChord, InputKey,
    InputSequence, KeyChord, KeyDisplayDialect, KeyName, ShortcutConflict, ShortcutDisplaySpec,
    TriggerPhase, detect_conflicts, is_forbidden_global_left_click,
};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::TextCtx;
use crate::kbd::{KbdSize, KbdVariant};
use crate::primitive::{glyphs, outlined, surface};
use crate::shortcut_hint::{OverflowPolicy, ShortcutHintDesc, emit_shortcut_hint};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};
use unbound_math::Vec2;
use crate::ergonomics::{AlignX, AlignY, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome};

/// 控件圆角半径。对齐 WinUI `ControlCornerRadius = 4`。
const HOTKEY_RADIUS: f32 = 4.0;

/// 判断按键事件是否为单独按下的修饰键（不含主键，不应作为合法快捷键提交）。
#[must_use]
pub fn is_modifier_only_chord(chord: &KeyChord) -> bool {
    match chord.key {
        KeyName::Named(name) => matches!(
            name.to_ascii_lowercase().as_str(),
            "control"
                | "ctrl"
                | "controlleft"
                | "controlright"
                | "shift"
                | "shiftleft"
                | "shiftright"
                | "alt"
                | "altleft"
                | "altright"
                | "meta"
                | "super"
                | "win"
                | "metaleft"
                | "metaright"
                | "superleft"
                | "superright"
        ),
        KeyName::Char(_) | KeyName::Function(_) => false,
    }
}

/// [`HotkeyInputDesc`] 的交互状态。
/// 多态录制器单次输入捕获结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyRecordOutcome {
    /// 未处于录制态或被忽略。
    Ignored,
    /// 按下 `Escape` 取消录制，保留旧绑定。
    Cancelled,
    /// 按下 `Backspace` / `Delete` 清除当前绑定。
    Cleared,
    /// 拦截系统保留键或全局无修饰左键。
    Rejected { reason: String },
    /// 成功录制（或追加序列步），附带分级冲突列表。
    Recorded { conflicts: Vec<ShortcutConflict> },
}

/// 判断和弦是否为系统保留键组合（如 `Ctrl+Alt+Delete`、`Alt+F4`、`Meta+L`）。
#[must_use]
pub fn is_reserved_system_chord(chord: InputChord) -> bool {
    match chord.key {
        InputKey::Named("Delete") if chord.ctrl && chord.alt => true,
        InputKey::Function(4) if chord.alt && !chord.ctrl && !chord.shift && !chord.meta => true,
        InputKey::Char('l' | 'L') if chord.meta && !chord.ctrl && !chord.alt && !chord.shift => {
            true
        }
        _ => false,
    }
}

/// [`HotkeyInputDesc`] 的交互状态（兼容单键 `KeyChord` 与全维度多步/多设备录制）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HotkeyInputState {
    /// 当前绑定的单步键盘组合（向后兼容旧接口）。
    pub chord: Option<KeyChord>,
    /// 当前录制的多设备 N 步和弦序列。
    pub sequence: Option<InputSequence>,
    /// 当前选择的触发时机（7 种生命周期阶段）。
    pub phase: TriggerPhase,
    /// 是否处于 `+ Sequence` 追加多步序列模式。
    pub append_sequence_mode: bool,
    /// 是否正在积极监听下一次输入。
    pub recording: bool,
    /// 捕获的组合键是否与其他绑定存在硬冲突。
    pub conflict: bool,
    /// 最近一次拦截原因（如全局无修饰左键或系统保留键）。
    pub rejected_reason: Option<String>,
    /// 最近一次检测到的分级冲突列表。
    pub conflicts: Vec<ShortcutConflict>,
}

/// 快捷键清除/录制指示按钮的确定性子节点 ID。
#[must_use]
pub const fn hotkey_clear_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x900
}

/// 将组合键格式化为标准的人类可读快捷键字符串（如 `"Ctrl+Shift+K"`、`"F12"`）。
#[must_use]
pub fn format_key_chord(chord: &KeyChord) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(5);
    if chord.ctrl {
        parts.push("Ctrl".to_owned());
    }
    if chord.alt {
        parts.push("Alt".to_owned());
    }
    if chord.shift {
        parts.push("Shift".to_owned());
    }
    if chord.meta {
        parts.push("Win".to_owned());
    }
    match chord.key {
        KeyName::Char(c) => {
            parts.push(c.to_ascii_uppercase().to_string());
        }
        KeyName::Named(name) => {
            parts.push(name.to_owned());
        }
        KeyName::Function(n) => {
            parts.push(format!("F{n}"));
        }
    }
    parts.join("+")
}

impl HotkeyInputState {
    /// 若已捕获快捷键，返回其格式化文本。
    #[must_use]
    pub fn formatted_chord(&self) -> Option<String> {
        self.chord.as_ref().map(format_key_chord)
    }

    /// 开始监听组合键。
    pub fn start_recording(&mut self) {
        self.recording = true;
        self.conflict = false;
    }

    /// 取消当前录制并保持原有绑定不变。
    pub fn cancel_recording(&mut self) {
        self.recording = false;
    }

    /// 清除已绑定的快捷键并停止录制。
    pub fn clear(&mut self) {
        self.chord = None;
        self.sequence = None;
        self.recording = false;
        self.append_sequence_mode = false;
        self.conflict = false;
        self.rejected_reason = None;
        self.conflicts.clear();
    }

    /// 若 `recording` 为 true 则处理捕获到的 `chord`：
    /// - 单独按下修饰键：拦截忽略并保持录制态（返回 `false`）；
    /// - 无修饰键 `Escape`：取消录制且保留旧绑定（返回 `false`）；
    /// - 无修饰键 `Backspace` / `Delete`：清除当前绑定并结束录制（返回 `true`）；
    /// - 其余有效组合键：写入 `chord`、结束录制并检查 `existing_bindings` 冲突（无冲突返回 `true`）。
    pub fn handle_key(&mut self, chord: KeyChord, existing_bindings: &[KeyChord]) -> bool {
        if !self.recording {
            return false;
        }
        if is_modifier_only_chord(&chord) {
            return false;
        }
        let no_mods = !chord.ctrl && !chord.alt && !chord.shift && !chord.meta;
        if no_mods {
            if let KeyName::Named(name) = chord.key {
                if name.eq_ignore_ascii_case("Escape") || name.eq_ignore_ascii_case("Esc") {
                    self.recording = false;
                    return false;
                }
                if name.eq_ignore_ascii_case("Backspace") || name.eq_ignore_ascii_case("Delete") {
                    self.clear();
                    return true;
                }
            }
        }
        self.conflict = existing_bindings.contains(&chord);
        self.chord = Some(chord);
        self.sequence = Some(InputSequence::single(InputChord::from(chord)));
        self.recording = false;
        !self.conflict
    }

    /// 切换触发时机（7 种阶段）。
    pub fn set_phase(&mut self, phase: TriggerPhase) {
        self.phase = phase;
    }

    /// 进入 `+ Sequence` 追加模式，等待录制下一步和弦。
    pub fn begin_append_sequence(&mut self) {
        self.recording = true;
        self.append_sequence_mode = true;
        self.rejected_reason = None;
    }

    /// 返回包含多步序列与触发时机的完整格式化文案。
    #[must_use]
    pub fn formatted_sequence(&self) -> Option<String> {
        let seq_text = self
            .sequence
            .as_ref()
            .map(InputSequence::display_label)
            .or_else(|| self.formatted_chord())?;
        if self.phase == TriggerPhase::Press {
            Some(seq_text)
        } else {
            Some(format!("{seq_text} [{}]", self.phase.label()))
        }
    }

    /// 捕获键盘（含独立修饰键）、鼠标全按键与滚轮输入，支持多步序列追加与安全护栏拦截。
    pub fn handle_input(
        &mut self,
        chord: InputChord,
        target_context: Option<&str>,
        existing: &[EffectiveBinding],
        command_id: &CommandId,
    ) -> HotkeyRecordOutcome {
        if !self.recording {
            return HotkeyRecordOutcome::Ignored;
        }
        self.rejected_reason = None;

        if chord.has_no_modifiers() {
            if let InputKey::Named(name) = chord.key {
                if name.eq_ignore_ascii_case("Escape") || name.eq_ignore_ascii_case("Esc") {
                    self.recording = false;
                    self.append_sequence_mode = false;
                    return HotkeyRecordOutcome::Cancelled;
                }
                if name.eq_ignore_ascii_case("Backspace") || name.eq_ignore_ascii_case("Delete") {
                    self.clear();
                    self.sequence = None;
                    self.append_sequence_mode = false;
                    self.conflicts.clear();
                    return HotkeyRecordOutcome::Cleared;
                }
            }
        }

        if is_reserved_system_chord(chord) {
            let reason = "Reserved system shortcut cannot be bound".to_owned();
            self.rejected_reason = Some(reason.clone());
            return HotkeyRecordOutcome::Rejected { reason };
        }

        let candidate_seq = if self.append_sequence_mode {
            let mut steps = self
                .sequence
                .as_ref()
                .map(|s| s.steps().to_vec())
                .unwrap_or_default();
            steps.push(chord);
            InputSequence::from(steps)
        } else {
            InputSequence::single(chord)
        };

        if is_forbidden_global_left_click(&candidate_seq, self.phase, target_context) {
            let reason = "Global unmodified Left Click is forbidden".to_owned();
            self.rejected_reason = Some(reason.clone());
            return HotkeyRecordOutcome::Rejected { reason };
        }

        let conflicts = detect_conflicts(
            command_id,
            &candidate_seq,
            self.phase,
            target_context,
            existing,
        );
        self.conflict = conflicts
            .iter()
            .any(|c| c.severity == ConflictSeverity::Hard);
        self.conflicts = conflicts.clone();
        self.sequence = Some(candidate_seq);
        self.recording = false;
        self.append_sequence_mode = false;
        HotkeyRecordOutcome::Recorded { conflicts }
    }
}

/// [`HotkeyInput`] 描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct HotkeyInputDesc {
    /// 边界矩形。
    pub rect: Rect,
    /// 显示的组合键文本（例如 `"Ctrl+K"`，向后兼容字符串构造与无障碍回退）。
    pub shortcut_text: String,
    /// 强类型多步/多设备输入序列（优先于 `shortcut_text` 解析）。
    pub sequence: Option<InputSequence>,
    /// 触发时机（默认 [`TriggerPhase::Press`]）。
    pub phase: TriggerPhase,
    /// 键帽显示方言（默认 [`KeyDisplayDialect::host_default()`]）。
    pub dialect: KeyDisplayDialect,
    /// 是否正在积极录制。
    pub recording: bool,
    /// 是否激活冲突警告。
    pub conflict: bool,
    /// 无障碍标签。
    pub label: String,
    /// 基础 z-index。
    pub z: u16,
}

impl HotkeyInputDesc {
    /// 创建快捷键录制器描述符。
    #[must_use]
    pub fn new(rect: Rect, shortcut_text: impl Into<String>) -> Self {
        Self {
            rect,
            shortcut_text: shortcut_text.into(),
            sequence: None,
            phase: TriggerPhase::Press,
            dialect: KeyDisplayDialect::host_default(),
            recording: false,
            conflict: false,
            label: "Shortcut Input".to_owned(),
            z: 600,
        }
    }

    /// 从强类型 [`InputSequence`] 创建快捷键录制器描述符。
    #[must_use]
    pub fn from_sequence(rect: Rect, sequence: InputSequence) -> Self {
        let label = sequence.display_label();
        Self {
            sequence: Some(sequence),
            ..Self::new(rect, label)
        }
    }

    /// 设置强类型输入序列。
    #[must_use]
    pub fn with_sequence(mut self, sequence: Option<InputSequence>) -> Self {
        self.sequence = sequence;
        self
    }

    /// 设置触发时机。
    #[must_use]
    pub const fn with_phase(mut self, phase: TriggerPhase) -> Self {
        self.phase = phase;
        self
    }

    /// 设置键帽显示方言。
    #[must_use]
    pub const fn with_dialect(mut self, dialect: KeyDisplayDialect) -> Self {
        self.dialect = dialect;
        self
    }

    /// 解析当前描述符对应的统一快捷键展示规格（优先使用 `sequence` + `phase`）。
    #[must_use]
    pub fn resolve_display_spec(&self) -> Option<ShortcutDisplaySpec> {
        let phase = (self.phase != TriggerPhase::Press).then_some(self.phase);
        if let Some(ref seq) = self.sequence {
            if !seq.is_empty() {
                return Some(ShortcutDisplaySpec::from_sequence(seq).with_phase(phase));
            }
        }
        if self.shortcut_text.is_empty() {
            return None;
        }
        unbound_input::parse_shortcut_str(&self.shortcut_text)
            .ok()
            .filter(|s| !s.is_empty())
            .map(|spec| {
                if phase.is_some() {
                    spec.with_phase(phase)
                } else {
                    spec
                }
            })
    }
}

/// 发射快捷键录制器（已绑定态内部基于 `ShortcutHint` + `KbdVariant::Plain` 渲染，空态/录制态由外框表达状态语义）。
#[must_use]
pub fn emit_hotkey_input(
    node: u64,
    desc: &HotkeyInputDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    emit_hotkey_input_with_text_ctx(node, desc, state, label_glyphs, None)
}

/// 发射快捷键录制器（支持传入 [`TextCtx`] 自动排版多步序列、鼠标/滚轮键帽与触发时机徽章）。
#[must_use]
pub fn emit_hotkey_input_with_text_ctx(
    node: u64,
    desc: &HotkeyInputDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
    text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(8 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let hovered = state.phase == PointerPhase::Hovered;
    // 描边对齐 WinUI 文本控件：常态 `ControlStrokeColorDefault`（1px），
    // 悬停 `ControlStrokeColorSecondary`，录制/聚焦用强调色，冲突用错误色。
    let border = if desc.conflict {
        Token::ERROR
    } else if desc.recording || state.focused {
        Token::PRIMARY
    } else if hovered {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CONTROL_STROKE
    };
    primitives.push(outlined(
        desc.rect,
        HOTKEY_RADIUS,
        // 填充 `ControlFillColorDefault`，悬停 `ControlFillColorSecondary`。
        if hovered {
            Token::CONTROL_HOVER
        } else {
            Token::CONTROL_FILL
        },
        border,
        1.0,
        0.0,
        desc.z,
    ));

    let slot_w = (desc.rect.width() - 32.0).max(16.0);
    let slot_x = desc.rect.origin.x + 6.0;
    let resolved_spec = if desc.recording {
        None
    } else {
        desc.resolve_display_spec()
    };

    let a11y_value = if let Some(ref spec) = resolved_spec {
        let hint_h = KbdSize::Sm.height();
        let hint_y = desc.rect.origin.y + (desc.rect.height() - hint_h) * 0.5;
        let hint_desc =
            ShortcutHintDesc::from_spec(Rect::new(slot_x, hint_y, slot_w, hint_h), spec.clone())
                .with_variant(KbdVariant::Plain)
                .with_size(KbdSize::Sm)
                .with_dialect(desc.dialect)
                .with_available_width(Some(slot_w))
                .with_overflow_policy(OverflowPolicy::Visible)
                .with_z(desc.z + 1);
        let hint_state = ControlState {
            disabled: state.disabled,
            ..ControlState::default()
        };
        let hint_out = emit_shortcut_hint(node ^ 0x484B_5F48, &hint_desc, hint_state, text_ctx);
        WidgetOutput::extend_primitives_and_payloads(
            &mut primitives,
            &mut payloads,
            hint_out.primitives,
            hint_out.payloads,
        );
        spec.a11y_label(desc.dialect)
    } else {
        // 空态/录制态不绘制多余内嵌胶囊，由外层输入框边框（PRIMARY 录制 / CONTROL_STROKE 空态）承担状态语义。
        if !label_glyphs.is_empty() {
            glyphs(
                label_glyphs,
                if desc.recording {
                    Token::TEXT_PRIMARY
                } else {
                    Token::TEXT_SECONDARY
                },
                desc.z + 3,
                &mut primitives,
                &mut payloads,
            );
        }
        desc.shortcut_text.clone()
    };

    let dot_r = Rect::new(
        desc.rect.max().x - 16.0,
        desc.rect.origin.y + (desc.rect.height() - 8.0) * 0.5,
        8.0,
        8.0,
    );
    primitives.push(surface(
        dot_r,
        4.0,
        if desc.conflict {
            Token::ERROR
        } else if desc.recording {
            Token::PRIMARY
        } else {
            Token::TEXT_SECONDARY
        },
        desc.z + 1,
    ));


    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Pointer)
    });
    let a11y_label = if desc.label.is_empty() {
        "Keyboard shortcut".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::TextInput, a11y_label, desc.rect)
        .clickable()
        .disabled(state.disabled)
        .with_value(a11y_value);
    a11y.actions.insert(A11yAction::SetValue);
    if desc.recording {
        a11y = a11y
            .with_description("Recording shortcut")
            .with_live(Live::Polite);
    }

    let text_input_mode = if !state.disabled && desc.recording {
        unbound_input::TextInputMode::active(false)
    } else {
        unbound_input::TextInputMode::None
    };

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        text_input_mode,
        ..Default::default()
    };

    if !state.disabled {
        let clear_key = hotkey_clear_node(node);
        let clear_r = Rect::new(dot_r.origin.x - 4.0, dot_r.origin.y - 4.0, 16.0, 16.0);
        out.with_sub_control(
            clear_key,
            HitRegion::new(clear_key, CONTROL_LAYER, u32::from(desc.z) + 1, clear_r)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, "Clear shortcut", clear_r).clickable(),
            true,
        );
    }

    out
}

impl HotkeyInputDesc {
    /// 创建无 Rect 的快捷键录制器描述符。
    #[must_use]
    pub fn shortcut(shortcut_text: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, shortcut_text)
    }

    /// 配置强类型多步/多设备输入序列。
    #[must_use]
    pub fn sequence(mut self, sequence: Option<unbound_input::InputSequence>) -> Self {
        self.sequence = sequence;
        self
    }

    /// 配置触发时机。
    #[must_use]
    pub const fn phase(mut self, phase: unbound_input::TriggerPhase) -> Self {
        self.phase = phase;
        self
    }

    /// 配置键帽显示方言。
    #[must_use]
    pub const fn dialect(mut self, dialect: unbound_input::KeyDisplayDialect) -> Self {
        self.dialect = dialect;
        self
    }

    /// 设置录制状态。
    #[must_use]
    pub fn recording(mut self, recording: bool) -> Self {
        self.recording = recording;
        self
    }

    /// 设置冲突告警状态。
    #[must_use]
    pub fn conflict(mut self, conflict: bool) -> Self {
        self.conflict = conflict;
        self
    }

    /// 设置无障碍标签。
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }
}

impl UiWidget for HotkeyInputDesc {
    type State = crate::hotkey_input::HotkeyInputState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::CompositeCustom {
            reason: "Hotkey recorder intercepts raw key chords while recording instead of standard text/IME input",
        };

    fn initial_state(&self) -> Self::State {
        crate::hotkey_input::HotkeyInputState {
            sequence: self.sequence.clone(),
            phase: self.phase,
            recording: self.recording,
            conflict: self.conflict,
            ..Default::default()
        }
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let hint_w = if let Some(spec) = self.resolve_display_spec() {
            crate::shortcut_hint::ShortcutHintDesc::from_spec(Rect::ZERO, spec)
                .with_variant(crate::kbd::KbdVariant::Plain)
                .with_size(crate::kbd::KbdSize::Sm)
                .with_dialect(self.dialect)
                .compute_layout(Some(text_ctx))
                .bounds
                .width()
        } else {
            text_ctx.measure_line(&self.shortcut_text, 12.5, 500).x
        };
        Vec2::new(
            (hint_w + 48.0).max(self.rect.width()).max(148.0),
            self.rect.height().max(32.0),
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    let clear_r = Rect::new(
                        rect.max().x - 20.0,
                        rect.origin.y + (rect.height() - 16.0) * 0.5,
                        16.0,
                        16.0,
                    );
                    if clear_r.contains_point(*pos)
                        && (state.chord.is_some() || state.sequence.is_some())
                    {
                        state.clear();
                        return WidgetReduceOutcome::consumed();
                    }
                    state.recording = !state.recording;
                    true
                }
                // shortcut-gate: allow: HotkeyInput 快捷键录制器需捕获原始物理按键
                WidgetInputEvent::KeyDown(chord) if state.recording => {
                    let _ = state.handle_key(*chord, &[]);
                    true
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.sequence = state.sequence.clone().or_else(|| self.sequence.clone());
        desc.phase = state.phase;
        if let Some(seq_text) = state.formatted_sequence() {
            desc.shortcut_text = seq_text;
        } else if state.sequence.is_none() && state.chord.is_none() {
            desc.shortcut_text.clear();
        }
        desc.recording = state.recording;
        desc.conflict = desc.conflict || state.conflict;
        let placeholder_glyphs = if desc.recording {
            let text_r = Rect::new(
                rect.origin.x + 12.0,
                rect.origin.y + 4.0,
                (rect.width() - 36.0).max(16.0),
                (rect.height() - 8.0).max(12.0),
            );
            text_ctx.shape_line(
                "Press a shortcut...",
                text_r,
                12.0,
                500,
                AlignX::Center,
                AlignY::Middle,
            )
        } else if desc.resolve_display_spec().is_none() {
            let text_r = Rect::new(
                rect.origin.x + 12.0,
                rect.origin.y + 4.0,
                (rect.width() - 36.0).max(16.0),
                (rect.height() - 8.0).max(12.0),
            );
            text_ctx.shape_line(
                "Not bound",
                text_r,
                12.0,
                500,
                AlignX::Center,
                AlignY::Middle,
            )
        } else {
            Vec::new()
        };
        crate::hotkey_input::emit_hotkey_input_with_text_ctx(
            node,
            &desc,
            control,
            &placeholder_glyphs,
            Some(text_ctx),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_headless::{FrameBuilder, Harness, NodeKind};

    #[test]
    fn hotkey_input_recording_escape_backspace_and_modifier_guard() {
        let existing = vec![KeyChord::character('s').with_ctrl()];
        let mut st = HotkeyInputState::default();

        // 未进入录制态时不响应按键。
        assert!(!st.handle_key(KeyChord::character('k').with_ctrl(), &existing));
        assert!(st.chord.is_none());

        // 正常录制组合键。
        st.start_recording();
        let ctrl_k = KeyChord::character('k').with_ctrl().with_shift();
        assert!(st.handle_key(ctrl_k, &existing));
        assert!(!st.recording);
        assert!(!st.conflict);
        assert_eq!(st.formatted_chord().as_deref(), Some("Ctrl+Shift+K"));

        // 单修饰键必须被拦截并保持录制态。
        st.start_recording();
        let lone_ctrl = KeyChord::named("ControlLeft").with_ctrl();
        assert!(!st.handle_key(lone_ctrl, &existing));
        assert!(st.recording);
        assert_eq!(st.chord, Some(ctrl_k));

        // Escape 取消录制且保留原绑定。
        assert!(!st.handle_key(KeyChord::named("Escape"), &existing));
        assert!(!st.recording);
        assert_eq!(st.chord, Some(ctrl_k));

        // 冲突检测：录制已占用的 Ctrl+S。
        st.start_recording();
        assert!(!st.handle_key(KeyChord::character('s').with_ctrl(), &existing));
        assert!(st.conflict);
        assert!(!st.recording);

        // Backspace 清除绑定。
        st.start_recording();
        assert!(st.handle_key(KeyChord::named("Backspace"), &existing));
        assert!(st.chord.is_none());
        assert!(!st.recording);
        assert!(!st.conflict);
    }

    #[test]
    fn hotkey_input_headless_geometry() {
        let rect = Rect::new(20.0, 20.0, 200.0, 32.0);
        let desc = HotkeyInputDesc::new(rect, "Ctrl+K");
        let out = emit_hotkey_input(1, &desc, ControlState::default(), &[]);
        // Plain 变体无键帽底板：1 外框 + ShortcutHint(Ctrl+K: 2 '+' 笔画) + 1 状态点 = 4 个图元。
        assert_eq!(out.primitives.len(), 4);

        // 空态与录制态均无多余内嵌胶囊（仅 1 外框 + 1 状态点 = 2 个图元），边框由外框承担状态语义。
        let empty_desc = HotkeyInputDesc::new(rect, "");
        let empty_out = emit_hotkey_input(1, &empty_desc, ControlState::default(), &[]);
        assert_eq!(empty_out.primitives.len(), 2);
        assert_eq!(
            empty_out.primitives[0].border_token_or_tex,
            u32::from(Token::CONTROL_STROKE.raw())
        );

        let mut rec_desc = HotkeyInputDesc::new(rect, "Press shortcut...");
        rec_desc.recording = true;
        let rec_out = emit_hotkey_input(1, &rec_desc, ControlState::default(), &[]);
        assert_eq!(rec_out.primitives.len(), 2);
        assert_eq!(
            rec_out.primitives[0].border_token_or_tex,
            u32::from(Token::PRIMARY.raw())
        );

        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect,
            "HotkeyInput",
        );
        frame.close();
        frame.close();
        assert!(Harness::assert_clean(&frame.build()).is_clean());
    }

    #[test]
    fn hotkey_input_renders_sequence_mouse_wheel_phase_and_compact_degradation() {
        use unbound_input::WheelDirection;

        let seq = InputSequence::from(vec![
            InputChord::character('k').with_ctrl(),
            InputChord::wheel(WheelDirection::Up),
        ]);
        let wide = HotkeyInputDesc::from_sequence(Rect::new(0.0, 0.0, 260.0, 32.0), seq.clone())
            .with_phase(TriggerPhase::Hold)
            .with_dialect(KeyDisplayDialect::Windows);
        let wide_out = emit_hotkey_input(1, &wide, ControlState::default(), &[]);
        // Plain 变体无键帽底板，仍包含外框、多步连接符、滚轮微图元与状态点。
        assert!(wide_out.primitives.len() >= 6);

        // 窄宽度下触发紧凑降级（隐藏 '+' 连接符，图元数减少）。
        let narrow = HotkeyInputDesc::from_sequence(Rect::new(0.0, 0.0, 96.0, 32.0), seq)
            .with_phase(TriggerPhase::Hold)
            .with_dialect(KeyDisplayDialect::Windows);
        let narrow_out = emit_hotkey_input(1, &narrow, ControlState::default(), &[]);
        assert!(narrow_out.primitives.len() < wide_out.primitives.len());
    }
}
