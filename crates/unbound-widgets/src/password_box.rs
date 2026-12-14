//! PasswordBox：掩码显示的密码输入框。
//!
//! 视觉复用 [`crate::text_input`] 的 TextBox 规律：32px 高、4px 圆角、
//! 聚焦态底部 2px 强调线。右侧内嵌「眼睛」按钮，按住时显示明文。
//! 明文与掩码之间只差要塑形的字符串，因此由状态提供
//! [`PasswordBoxState::masked_text`] 与 [`PasswordBoxState::display_text`]。

use accesskit::{Role, Toggled};
use unbound_a11y::{A11yAction, A11yNode};
use unbound_gpu::data::{PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion, KeyChord, KeyName, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, instance, outlined, surface};
use crate::text_input::{TEXT_INPUT_LAYER, focus_underline};
use crate::{
    AlignX, AlignY, ControlState, PointerPhase, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome, WidgetOutput,
};

/// 掩码字符（U+25CF 实心圆点）。以转义书写，避免在源码里引入非 ASCII 字面量。
pub const MASK_CHAR: char = '\u{25cf}';
/// 圆角半径。对齐 WinUI `ControlCornerRadius = 4`。
pub const PASSWORD_BOX_RADIUS: f32 = 4.0;
/// 标准高度。对齐 WinUI `TextControlThemeMinHeight = 32`。
pub const PASSWORD_BOX_HEIGHT: f32 = 32.0;
/// 默认字号。对齐 WinUI `ControlContentThemeFontSize = 14`。
pub const PASSWORD_BOX_FONT_SIZE: f32 = 14.0;
/// 内嵌眼睛按钮宽度。对齐 WinUI TextBox 模板的 30px 内嵌按钮。
pub const PASSWORD_BOX_INNER_BUTTON_WIDTH: f32 = 30.0;
/// 内嵌按钮外边距。对齐 WinUI `TextBoxInnerButtonMargin = 0,4,4,4`。
pub const PASSWORD_BOX_INNER_BUTTON_MARGIN: f32 = 4.0;

/// 密码框描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct PasswordBoxDesc {
    /// 控件矩形。
    pub rect: Rect,
    /// 无障碍标签。
    pub label: String,
    /// 空内容时显示的占位文本。
    pub placeholder: String,
    /// 禁用交互。
    pub disabled: bool,
    /// 绘制顺序键。
    pub z: u16,
    /// 圆角半径。
    pub radius: f32,
    /// 字号（供调用方塑形时使用）。
    pub font_size: f32,
}

impl PasswordBoxDesc {
    /// 使用默认度量创建密码框。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            label: String::new(),
            placeholder: String::new(),
            disabled: false,
            z: 709,
            radius: PASSWORD_BOX_RADIUS,
            font_size: PASSWORD_BOX_FONT_SIZE,
        }
    }

    /// 构造带默认 200px 宽度与 32px 高度的密码框。
    #[must_use]
    pub fn password(placeholder: impl Into<String>) -> Self {
        Self::new(Rect::new(0.0, 0.0, 200.0, PASSWORD_BOX_HEIGHT)).with_placeholder(placeholder)
    }

    /// 设置绘制深度。
    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 设置圆角半径。
    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    /// 设置字号。
    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    /// 设置占位文本。
    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// 设置无障碍标签。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 设置为禁用状态。
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 右侧「显示明文」眼睛按钮矩形。
    #[must_use]
    pub fn reveal_rect(&self) -> Rect {
        let height = (self.rect.size.y - PASSWORD_BOX_INNER_BUTTON_MARGIN * 2.0).max(16.0);
        Rect::new(
            self.rect.max().x - PASSWORD_BOX_INNER_BUTTON_MARGIN - PASSWORD_BOX_INNER_BUTTON_WIDTH,
            self.rect.origin.y + PASSWORD_BOX_INNER_BUTTON_MARGIN,
            PASSWORD_BOX_INNER_BUTTON_WIDTH,
            height,
        )
    }

    /// 无障碍标签：为空时回退到占位文本。
    #[must_use]
    pub fn accessible_label(&self) -> String {
        if self.label.is_empty() {
            self.placeholder.clone()
        } else {
            self.label.clone()
        }
    }
}

/// 密码框状态：明文缓冲区与是否按住显示明文。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PasswordBoxState {
    /// 明文缓冲区。
    pub text: String,
    /// 是否显示明文（按住眼睛按钮）。
    pub reveal: bool,
}

impl PasswordBoxState {
    /// 创建空密码框状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 创建预填明文的密码框状态。
    #[must_use]
    pub fn with_text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            reveal: false,
        }
    }

    /// 掩码文本：每个字符替换为一个 `MASK_CHAR`。
    #[must_use]
    pub fn masked_text(&self) -> String {
        let count = self.text.chars().count();
        let mut masked = String::with_capacity(count * MASK_CHAR.len_utf8());
        for _ in 0..count {
            masked.push(MASK_CHAR);
        }
        masked
    }

    /// 调用方应实际塑形并绘制的文本。
    #[must_use]
    pub fn display_text(&self) -> String {
        if self.reveal {
            self.text.clone()
        } else {
            self.masked_text()
        }
    }

    /// 切换明文显示。
    pub fn toggle_reveal(&mut self) {
        self.reveal = !self.reveal;
    }

    /// 插入文本字符。
    pub fn insert_text(&mut self, text: &str) {
        self.text.push_str(text);
    }

    /// 删除最后一个字符。
    pub fn backspace(&mut self) -> bool {
        self.text.pop().is_some()
    }

    /// 清空密码。
    pub fn clear(&mut self) {
        self.text.clear();
    }

    /// 处理统一命令系统的密码显隐切换命令（`PASSWORD_TOGGLE_REVEAL`）。
    pub fn handle_command(&mut self, id: &unbound_input::CommandId) -> bool {
        if id.as_str() == unbound_input::commands::builtin_commands::PASSWORD_TOGGLE_REVEAL {
            self.toggle_reveal();
            true
        } else {
            false
        }
    }

    /// 处理基础键盘输入（退格、清空与原生字符插入），若状态发生改变则返回 `true`。
    pub fn handle_key(&mut self, chord: &KeyChord) -> bool {
        match chord.key {
            KeyName::Named("Backspace") => self.backspace(),
            KeyName::Named("Escape") => {
                if !self.text.is_empty() {
                    self.clear();
                    true
                } else {
                    false
                }
            }
            KeyName::Char(c) if !chord.ctrl && !chord.alt && !chord.meta && !c.is_control() => {
                self.text.push(c);
                true
            }
            _ => false,
        }
    }
}

impl UiWidget for PasswordBoxDesc {
    type State = PasswordBoxState;

    fn initial_state(&self) -> Self::State {
        if self.label.is_empty() {
            PasswordBoxState::new()
        } else {
            PasswordBoxState::with_text(&self.label)
        }
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let sample = if !self.label.is_empty() {
            self.label.as_str()
        } else {
            self.placeholder.as_str()
        };
        let measured = text_ctx.measure_line(sample, self.font_size, 400);
        Vec2::new(
            (measured.x + 44.0).max(self.rect.width()).max(160.0),
            PASSWORD_BOX_HEIGHT,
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
            if self.disabled {
                return WidgetReduceOutcome::ignored();
            }
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    let mut desc = self.clone();
                    desc.rect = rect;
                    if desc.reveal_rect().contains_point(*pos) {
                        state.toggle_reveal();
                        true
                    } else {
                        true
                    }
                }
                WidgetInputEvent::Command { id, .. } => state.handle_command(id),
                WidgetInputEvent::TextInput(text) => {
                    state.insert_text(text);
                    true
                }
                WidgetInputEvent::KeyDown(chord) => {
                    // 普通可打印字符统一由 `WidgetInputEvent::TextInput` 插入（保留 Shift 大小写与符号），
                    // 避免 `KeyChord` 归一化小写吞掉大写字母或与桌面文本投递产生重复插入。
                    if matches!(chord.key, KeyName::Char(_)) && !chord.ctrl && !chord.alt && !chord.meta
                    {
                        false
                    } else {
                        state.handle_key(chord)
                    }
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
        let display = state.display_text();
        let sample = if state.text.is_empty() {
            desc.placeholder.as_str()
        } else {
            &display
        };
        let text_rect = Rect::new(
            rect.origin.x + 11.0,
            rect.origin.y,
            (rect.width() - 48.0).max(0.0),
            rect.height(),
        );
        let mut glyphs = text_ctx.shape_line(
            sample,
            text_rect,
            desc.font_size,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_password_box(node, &desc, state, control, &mut glyphs)
    }
}

/// 眼睛按钮的确定性子节点键。
#[must_use]
pub const fn reveal_button_node(node: u64) -> u64 {
    node ^ 0x0050_4245_5945
}

/// 输出密码框的图元、命中区域与语义节点。
#[must_use]
pub fn emit_password_box(
    node: u64,
    desc: &PasswordBoxDesc,
    state: &PasswordBoxState,
    control: ControlState,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let z = desc.z;
    let radii = [desc.radius; 4];
    let disabled = control.disabled || desc.disabled;
    let eye = desc.reveal_rect();

    // TextBox 的三态填充：`ControlFillColorDefault` / `Secondary` / `Disabled`。
    let fill = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if control.phase == PointerPhase::Hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    let ink = if disabled {
        Token::TEXT_DISABLED
    } else if state.text.is_empty() {
        Token::TEXT_SECONDARY
    } else {
        Token::TEXT_PRIMARY
    };
    // 眼睛按钮：WinUI 规范仅在聚焦、未禁用且有输入内容时显示；未聚焦或禁用时置空占位保持图元数量恒定。
    let show_eye = control.focused && !disabled && !state.text.is_empty();
    let eye_fill = if show_eye && control.phase == PointerPhase::Hovered {
        Token::CONTROL_HOVER
    } else {
        Token::NONE
    };
    let eye_ink = if !show_eye {
        Token::NONE
    } else if state.reveal {
        Token::PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(10 + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());

    primitives.push(surface(rect, desc.radius, fill, z));
    primitives.push(outlined(
        rect,
        desc.radius,
        Token::NONE,
        border,
        1.0,
        0.0,
        z + 1,
    ));
    // 底边强描边：WinUI 输入框下沿使用 ControlStrongStrokeColorDefault。
    let underline = if disabled || control.focused {
        Token::NONE
    } else {
        Token::CONTROL_STROKE_STRONG
    };
    let inset = desc.radius.min(rect.size.x * 0.5);
    primitives.push(instance(
        Rect::new(
            rect.origin.x + inset,
            rect.max().y - 1.0,
            (rect.size.x - inset * 2.0).max(0.0),
            1.0,
        ),
        [0.0; 4],
        underline,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Border,
        z + 1,
    ));
    // 聚焦态底部 2px 强调线；与 TextBox 使用同一实现。
    primitives.push(focus_underline(
        rect,
        desc.radius,
        z + 1,
        if control.focused && !disabled {
            1.0
        } else {
            0.0
        },
    ));

    // 眼睛按钮：悬停浅底 + 一个圆环与瞳孔。始终写入，确保图元数量恒定。
    primitives.push(surface(eye, 4.0, eye_fill, z + 1));
    let icon = 14.0;
    let ring = Rect::new(
        eye.center().x - icon * 0.5,
        eye.center().y - icon * 0.5,
        icon,
        icon,
    );
    primitives.push(outlined(
        ring,
        icon * 0.5,
        Token::NONE,
        eye_ink,
        1.5,
        0.0,
        z + 2,
    ));
    primitives.push(surface(
        Rect::new(eye.center().x - 2.0, eye.center().y - 2.0, 4.0, 4.0),
        2.0,
        eye_ink,
        z + 2,
    ));

    emit_glyphs(glyphs, ink, z + 2, &mut primitives, &mut payloads);

    let hit = (!disabled).then(|| {
        HitRegion::new(node, TEXT_INPUT_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded { radii, corner_n: 2.0 })
            .with_cursor(CursorKind::Text)
    });

    let a11y_label = {
        let label = desc.accessible_label();
        if label.is_empty() {
            "Password".to_owned()
        } else {
            label
        }
    };
    // 密码框语义始终使用 Role::PasswordInput 且保持掩码脱敏，避免明文密码暴露给外部辅助技术。
    let mut a11y = A11yNode::new(Role::PasswordInput, a11y_label, rect)
        .clickable()
        .disabled(disabled)
        .with_value(state.masked_text());
    if !desc.placeholder.is_empty() {
        a11y = a11y.with_placeholder(desc.placeholder.clone());
    }
    a11y.actions.insert(A11yAction::SetValue);
    a11y.actions.insert(A11yAction::ReplaceSelectedText);
    a11y.actions.insert(A11yAction::SetTextSelection);
    a11y.actions.insert(A11yAction::Focus);

    let text_input_mode = if !disabled {
        unbound_input::TextInputMode::active_with_cursor_area(
            false,
            [rect.origin.x, rect.origin.y, rect.size.x, rect.size.y],
        )
    } else {
        unbound_input::TextInputMode::None
    };

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        text_input_mode,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_text_input(text_input_mode)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::PASSWORD_BOX),
        );
    }

    if !disabled {
        let eye_key = reveal_button_node(node);
        let eye_label = if state.reveal {
            "Hide password"
        } else {
            "Show password"
        };
        out.with_sub_control(
            eye_key,
            HitRegion::new(eye_key, TEXT_INPUT_LAYER, u32::from(z) + 1, eye)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, eye_label, eye)
                .clickable()
                .with_toggled(if state.reveal {
                    Toggled::True
                } else {
                    Toggled::False
                }),
            true,
        );
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> PasswordBoxDesc {
        PasswordBoxDesc::new(Rect::new(0.0, 0.0, 220.0, PASSWORD_BOX_HEIGHT))
            .with_placeholder("Password")
    }

    #[test]
    fn masked_text_replaces_every_scalar_with_the_mask_character() {
        let state = PasswordBoxState::with_text("hunter2");
        assert_eq!(state.masked_text(), MASK_CHAR.to_string().repeat(7));
        assert_eq!(state.display_text(), state.masked_text());
        assert_eq!(
            state.masked_text().chars().count(),
            state.text.chars().count()
        );
    }

    #[test]
    fn revealing_shows_the_plain_buffer_and_toggles_back() {
        let mut state = PasswordBoxState::with_text("s3cret");
        assert_eq!(state.display_text(), MASK_CHAR.to_string().repeat(6));
        state.toggle_reveal();
        assert_eq!(state.display_text(), "s3cret");
        state.toggle_reveal();
        assert_eq!(state.display_text(), MASK_CHAR.to_string().repeat(6));
    }

    #[test]
    fn the_eye_button_is_a_separate_sub_control() {
        let out = emit_password_box(
            7,
            &desc(),
            &PasswordBoxState::with_text("abc"),
            ControlState::default(),
            &mut [],
        );
        assert_eq!(out.sub_hits.len(), 1);
        assert_eq!(out.sub_hits[0].node, reveal_button_node(7));
        assert!(out.sub_hits[0].bounds.max().x <= desc().rect.max().x);
        assert_eq!(out.sub_a11y.len(), 1);
        assert_eq!(out.sub_a11y[0].1.role, Role::Button);
        assert!(out.focus_emits.iter().any(|e| matches!(e, crate::FocusEmit::Node(n) if n.id == unbound_input::FocusId::new(reveal_button_node(7)))));
        let node = out.a11y.expect("reachable");
        assert_eq!(node.role, Role::PasswordInput);
        assert_eq!(node.value, MASK_CHAR.to_string().repeat(3));
    }

    #[test]
    fn hover_changes_the_field() {
        let idle = emit_password_box(
            1,
            &desc(),
            &PasswordBoxState::with_text("abc"),
            ControlState::default(),
            &mut [],
        );
        let hovered = emit_password_box(
            1,
            &desc(),
            &PasswordBoxState::with_text("abc"),
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &mut [],
        );
        assert_ne!(idle.primitives, hovered.primitives);
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
        let mut counts = Vec::new();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        counts.push(
                            emit_password_box(
                                1,
                                &desc(),
                                &PasswordBoxState::with_text("abc"),
                                state,
                                &mut [],
                            )
                            .primitives
                            .len(),
                        );
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn keyboard_operations_modify_state() {
        let mut state = PasswordBoxState::new();
        state.insert_text("123");
        assert_eq!(state.text, "123");
        state.insert_text("4");
        assert_eq!(state.text, "1234");
        assert!(state.backspace());
        assert_eq!(state.text, "123");

        let chord_char = KeyChord::character('5');
        assert!(state.handle_key(&chord_char));
        assert_eq!(state.text, "1235");

        let chord_bs = KeyChord::named("Backspace");
        assert!(state.handle_key(&chord_bs));
        assert_eq!(state.text, "123");

        assert!(state.handle_command(&unbound_input::CommandId::new(
            unbound_input::commands::builtin_commands::PASSWORD_TOGGLE_REVEAL,
        )));
        assert!(state.reveal);

        let chord_esc = KeyChord::named("Escape");
        assert!(state.handle_key(&chord_esc));
        assert_eq!(state.text, "");
    }

    #[test]
    fn password_box_masks_a11y_value_and_uses_password_input_role() {
        let desc = PasswordBoxDesc::new(Rect::new(0.0, 0.0, 220.0, 32.0))
            .with_placeholder("Enter password");
        let mut state = PasswordBoxState::new();
        state.text = "SuperSecret!".to_owned();
        let out = emit_password_box(1, &desc, &state, ControlState::default(), &mut []);
        let a11y = out.a11y.expect("password box a11y");
        assert_eq!(a11y.role, Role::PasswordInput);
        assert!(!a11y.value.contains("SuperSecret"));
        assert_eq!(a11y.placeholder, "Enter password");
    }
}
