//! 带说明文本的复选框（`CheckBoxWithDescription`）。
//!
//! 对齐 DevWinUI `CheckBoxWithDescription`：左侧绘制标准复选框与勾选矢量钩，
//! 右侧上下排列主标签与次级说明文本，支持禁用态与危险语义强调，并在所有交互状态下维持恒定图元数。

use accesskit::{Role, Toggled};
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, FocusId, FocusNode, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 外框与复选框圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const BOX_RADIUS: f32 = 4.0;
/// 复选框尺寸（对齐 WinUI `CheckBoxSize = 20.0`）。
pub(crate) const CHECK_SIZE: f32 = 20.0;
/// 卡片水平内边距（逻辑像素）。
pub(crate) const PADDING_X: f32 = 10.0;
/// 复选框与文本列之间的间距（逻辑像素）。
pub(crate) const TEXT_GAP: f32 = 10.0;
/// 主标签字号（逻辑像素）。
pub(crate) const TITLE_FONT_SIZE: f32 = 13.0;
/// 副标题说明字号（逻辑像素）。
pub(crate) const DESC_FONT_SIZE: f32 = 11.0;

/// 带说明文本复选框的语义强调色调。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CheckBoxWithDescriptionTone {
    /// 标准中性卡片样式（默认）。
    #[default]
    Default,
    /// 不可逆或高风险破坏性选项的柔和危险强调样式（柔和危险底色与危险描边）。
    Danger,
}

/// 带说明文本的复选框描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct CheckBoxWithDescriptionDesc {
    /// 控件外框矩形。
    pub rect: Rect,
    /// 主标签文本。
    pub title: String,
    /// 次级说明文本。
    pub description: String,
    /// 是否处于勾选状态。
    pub checked: bool,
    /// 是否处于禁用状态（柔和禁用视觉、阻断交互、无障碍禁用语义）。
    pub disabled: bool,
    /// 卡片语义强调色调（默认中性；不可逆危险选项可切换为 [`CheckBoxWithDescriptionTone::Danger`]）。
    pub tone: CheckBoxWithDescriptionTone,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl CheckBoxWithDescriptionDesc {
    /// 创建带说明文本的复选框描述符。
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            rect,
            title: title.into(),
            description: description.into(),
            checked: true,
            disabled: false,
            tone: CheckBoxWithDescriptionTone::Default,
            label: "CheckBoxWithDescription".to_owned(),
            z: 710.0,
        }
    }

    /// 设置勾选状态。
    #[must_use]
    pub const fn with_checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// 设置禁用状态（柔和禁用视觉、阻断指针与焦点交互，并同步无障碍禁用语义）。
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 设置语义强调色调（例如不可逆破坏性选项使用 [`CheckBoxWithDescriptionTone::Danger`]）。
    #[must_use]
    pub const fn with_tone(mut self, tone: CheckBoxWithDescriptionTone) -> Self {
        self.tone = tone;
        self
    }

    /// 设置无障碍名称。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 与 DevWinUI `CheckBoxWithDescription` 对齐的默认样例描述符。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Auto Save", "Save changes automatically").with_checked(true)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射带说明文本的复选框图元（不含文本字形塑形）。
#[must_use]
pub fn emit_checkbox_with_description(
    node: u64,
    desc: &CheckBoxWithDescriptionDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_checkbox_with_description_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射带说明文本的复选框图元，并通过外部字形塑形回调绘制主标签与说明文本。
#[must_use]
pub fn emit_checkbox_with_description_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &CheckBoxWithDescriptionDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = desc.disabled || state.disabled;
    let danger = !disabled && desc.tone == CheckBoxWithDescriptionTone::Danger;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
    let is_checked = desc.checked || state.selected;

    let card_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if danger {
        Token::ERROR_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CARD_BG
    };
    let card_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if danger {
        Token::INPUT_BORDER_ERROR
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let box_fill = if disabled {
        if is_checked {
            Token::CONTROL_STRONG_STROKE_DISABLED
        } else {
            Token::CONTROL_ALT_FILL_DISABLED
        }
    } else if is_checked {
        if danger {
            Token::ERROR
        } else if pressed {
            Token::PRIMARY_PRESSED
        } else if hovered {
            Token::PRIMARY_HOVER
        } else {
            Token::PRIMARY
        }
    } else {
        Token::CONTROL_ALT_FILL_SECONDARY
    };
    let box_border = if disabled {
        Token::CONTROL_STRONG_STROKE_DISABLED
    } else if is_checked {
        box_fill
    } else if danger {
        Token::INPUT_BORDER_ERROR
    } else {
        Token::CONTROL_STROKE_STRONG
    };
    let check_color = if !is_checked {
        Token::NONE
    } else if disabled {
        Token::TEXT_DISABLED
    } else if danger {
        Token::ON_ERROR
    } else {
        Token::ON_PRIMARY
    };
    let title_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let desc_color = if disabled {
        Token::TEXT_DISABLED
    } else if danger {
        Token::ERROR
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(5);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        BOX_RADIUS,
        card_bg,
        card_border,
        1.0,
        0.0,
        base_z,
    ));

    let check_rect = Rect::new(
        desc.rect.origin.x + PADDING_X,
        desc.rect.origin.y + (desc.rect.height() - CHECK_SIZE).max(0.0) * 0.5,
        CHECK_SIZE,
        CHECK_SIZE,
    );
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    primitives.push(outlined(
        check_rect,
        BOX_RADIUS,
        box_fill,
        box_border,
        1.0,
        0.0,
        layer_z,
    ));

    // 恒定发射两条勾选折线（未勾选时使用 Token::NONE），确保 Stable Shape。
    let x = check_rect.origin.x;
    let y = check_rect.origin.y;
    curve_stroke(
        [x + 4.5, y + 10.0],
        [x + 8.5, y + 14.0],
        1.75,
        check_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [x + 8.5, y + 14.0],
        [x + 15.5, y + 6.5],
        1.75,
        check_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let text_x = check_rect.origin.x + CHECK_SIZE + TEXT_GAP;
    let title_quads = shape(
        &desc.title,
        Vec2::new(text_x, desc.rect.origin.y + 8.0),
        TITLE_FONT_SIZE,
    );
    emit_glyphs(
        &title_quads,
        title_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let desc_quads = shape(
        &desc.description,
        Vec2::new(text_x, desc.rect.origin.y + 26.0),
        DESC_FONT_SIZE,
    );
    emit_glyphs(
        &desc_quads,
        desc_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [BOX_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some({
            let a11y_name = if desc.title.is_empty() {
                desc.label.clone()
            } else {
                desc.title.clone()
            };
            let mut a11y_node = A11yNode::new(Role::CheckBox, a11y_name, desc.rect)
                .clickable()
                .disabled(disabled)
                .with_toggled(if is_checked {
                    Toggled::True
                } else {
                    Toggled::False
                });
            if !desc.description.is_empty() {
                a11y_node = a11y_node.with_description(desc.description.clone());
            }
            a11y_node
        }),
        focusable: !disabled,
        focus_visual: (state.focus_visible && !disabled)
            .then(|| crate::FocusVisualSpec::composite(desc.rect, 4.0)),
        ..Default::default()
    };
    if !disabled {
        out.push_focus_node(
            FocusNode::new(FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Toggle),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use accesskit::{Role, Toggled};
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::checkbox_with_description::{
        CheckBoxWithDescriptionDesc, CheckBoxWithDescriptionTone, emit_checkbox_with_description,
    };
    use crate::ergonomics::{
        UiWidget, WidgetEventHandling, WidgetInputEvent, WidgetIntent, WidgetReduceCtx,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_auto_save_copy() {
        let desc = CheckBoxWithDescriptionDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 48.0));
        assert_eq!(desc.title, "Auto Save");
        assert_eq!(desc.description, "Save changes automatically");
        assert!(desc.checked);
        assert!(!desc.disabled);
        assert_eq!(desc.tone, CheckBoxWithDescriptionTone::Default);
    }

    #[test]
    fn primitive_count_is_constant_across_96_states() {
        let base = CheckBoxWithDescriptionDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 48.0));
        let mut counts = Vec::with_capacity(96);
        for tone in [
            CheckBoxWithDescriptionTone::Default,
            CheckBoxWithDescriptionTone::Danger,
        ] {
            for desc_disabled in [false, true] {
                for checked in [false, true] {
                    let desc = base
                        .clone()
                        .with_tone(tone)
                        .with_disabled(desc_disabled)
                        .with_checked(checked);
                    for phase in [
                        PointerPhase::Idle,
                        PointerPhase::Hovered,
                        PointerPhase::Pressed,
                    ] {
                        for focused in [false, true] {
                            for state_disabled in [false, true] {
                                let state = ControlState {
                                    phase,
                                    focused,
                                    focus_visible: focused,
                                    disabled: state_disabled,
                                    selected: checked,
                                };
                                counts.push(
                                    emit_checkbox_with_description(1, &desc, state)
                                        .primitives
                                        .len(),
                                );
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(counts.len(), 96);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn disabled_desc_blocks_interaction_and_sets_a11y_disabled() {
        let rect = Rect::new(0.0, 0.0, 280.0, 52.0);
        let desc = CheckBoxWithDescriptionDesc::new(
            rect,
            "Application files (Required)",
            "Core binaries are always removed.",
        )
        .with_checked(true)
        .with_disabled(true);

        let hovered_state = ControlState {
            phase: PointerPhase::Hovered,
            focused: true,
            focus_visible: true,
            disabled: false,
            selected: false,
        };
        let out = emit_checkbox_with_description(7, &desc, hovered_state);

        assert!(out.hit.is_none(), "disabled control must not emit hit region");
        assert!(!out.focusable, "disabled control must not be focusable");
        assert!(
            out.focus_visual.is_none(),
            "disabled control must not emit focus visual"
        );
        assert!(
            out.focus_emits.is_empty(),
            "disabled control must not register focus node"
        );

        let a11y = out.a11y.expect("a11y node present");
        assert_eq!(a11y.role, Role::CheckBox);
        assert!(a11y.disabled, "a11y node must expose disabled semantics");
        assert_eq!(a11y.toggled, Some(Toggled::True));
        assert_eq!(a11y.description, "Core binaries are always removed.");

        // 卡片背景与边框进入柔和禁用态令牌。
        assert_eq!(
            out.primitives[0].fill_token_or_uv,
            u32::from(Token::CONTROL_DISABLED_BG.raw())
        );
        assert_eq!(
            out.primitives[0].border_token_or_tex,
            u32::from(Token::CONTROL_DISABLED_BORDER.raw())
        );
    }

    #[test]
    fn danger_tone_applies_soft_danger_surface_and_border_tokens() {
        let rect = Rect::new(0.0, 0.0, 280.0, 52.0);
        let desc = CheckBoxWithDescriptionDesc::new(
            rect,
            "User data & settings",
            "Preferences and local databases will be permanently deleted.",
        )
        .with_checked(true)
        .with_tone(CheckBoxWithDescriptionTone::Danger);

        let out = emit_checkbox_with_description(9, &desc, ControlState::default());
        assert!(out.hit.is_some());
        assert!(out.focusable);
        assert_eq!(out.focus_emits.len(), 1);

        // 卡片使用柔和危险底色与危险描边，勾选框使用危险主色与高对比度前景色。
        assert_eq!(
            out.primitives[0].fill_token_or_uv,
            u32::from(Token::ERROR_SOFT.raw())
        );
        assert_eq!(
            out.primitives[0].border_token_or_tex,
            u32::from(Token::INPUT_BORDER_ERROR.raw())
        );
        assert_eq!(
            out.primitives[1].fill_token_or_uv,
            u32::from(Token::ERROR.raw())
        );
        assert_eq!(
            out.primitives[2].fill_token_or_uv,
            u32::from(Token::ON_ERROR.raw())
        );
        assert_eq!(
            out.primitives[3].fill_token_or_uv,
            u32::from(Token::ON_ERROR.raw())
        );

        // 当同时禁用与危险语义时，禁用态视觉优先且交互被阻断。
        let disabled_danger = desc.with_disabled(true);
        let disabled_out =
            emit_checkbox_with_description(9, &disabled_danger, ControlState::default());
        assert_eq!(
            disabled_out.primitives[0].fill_token_or_uv,
            u32::from(Token::CONTROL_DISABLED_BG.raw())
        );
        assert!(disabled_out.hit.is_none());
    }

    #[test]
    fn ui_widget_reduce_respects_disabled_and_toggles_when_enabled() {
        let rect = Rect::new(0.0, 0.0, 260.0, 52.0);
        let ctx = WidgetReduceCtx::default();
        let click = WidgetInputEvent::PointerDown {
            pos: unbound_math::Vec2::new(20.0, 20.0),
            button: unbound_input::PointerButton::Left,
            click_count: 1,
            shift: false,
        };

        let disabled_desc = CheckBoxWithDescriptionDesc::new(rect, "Locked", "Always selected")
            .with_checked(true)
            .with_disabled(true);
        let mut state = disabled_desc.initial_state();
        let outcome = disabled_desc.reduce(&mut state, rect, &click, &ctx);
        assert_eq!(outcome.handling, WidgetEventHandling::Ignored);
        assert!(outcome.intent.is_none());
        assert!(state, "disabled checkbox must remain checked");

        let enabled_desc = CheckBoxWithDescriptionDesc::new(rect, "User data", "Irreversible")
            .with_checked(false)
            .with_tone(CheckBoxWithDescriptionTone::Danger);
        let mut enabled_state = enabled_desc.initial_state();
        let outcome = enabled_desc.reduce(&mut enabled_state, rect, &click, &ctx);
        assert_eq!(outcome.handling, WidgetEventHandling::Observed);
        assert_eq!(outcome.intent, Some(WidgetIntent::Toggle(true)));
        assert!(enabled_state);
    }
}
