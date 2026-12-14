//! 带说明文本的复选框（`CheckBoxWithDescription`）。
//!
//! 对齐 DevWinUI `CheckBoxWithDescription`：左侧绘制标准复选框与勾选矢量钩，
//! 右侧上下排列主标签与次级说明文本，并在 24 态下维持恒定图元数。

use accesskit::{Role, Toggled};
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 外框与复选框圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const BOX_RADIUS: f32 = 4.0;
/// 复选框尺寸（对齐 WinUI `CheckBoxSize = 20.0`）。
const CHECK_SIZE: f32 = 20.0;
/// 卡片内边距（逻辑像素）。
const PADDING_X: f32 = 10.0;
/// 主标签字号（逻辑像素）。
const TITLE_FONT_SIZE: f32 = 13.0;
/// 副标题说明字号（逻辑像素）。
const DESC_FONT_SIZE: f32 = 11.0;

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
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
    let is_checked = desc.checked || state.selected;

    let card_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CARD_BG
    };
    let card_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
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
        if pressed {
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
    } else {
        Token::CONTROL_STROKE_STRONG
    };
    let check_color = if !is_checked {
        Token::NONE
    } else if disabled {
        Token::TEXT_DISABLED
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

    let text_x = check_rect.origin.x + CHECK_SIZE + 10.0;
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

    WidgetOutput {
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
            let mut node = A11yNode::new(Role::CheckBox, desc.title.clone(), desc.rect)
                .clickable()
                .disabled(disabled)
                .with_toggled(if desc.checked {
                    Toggled::True
                } else {
                    Toggled::False
                });
            if !desc.description.is_empty() {
                node = node.with_description(desc.description.clone());
            }
            node
        }),
        focusable: !disabled,
        focus_visual: (state.focus_visible && !disabled)
            .then(|| crate::FocusVisualSpec::composite(desc.rect, 4.0)),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::checkbox_with_description::{
        emit_checkbox_with_description, CheckBoxWithDescriptionDesc,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_auto_save_copy() {
        let desc = CheckBoxWithDescriptionDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 48.0));
        assert_eq!(desc.title, "Auto Save");
        assert_eq!(desc.description, "Save changes automatically");
        assert!(desc.checked);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = CheckBoxWithDescriptionDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 48.0));
        let mut counts = Vec::with_capacity(24);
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
                            emit_checkbox_with_description(1, &desc, state)
                                .primitives
                                .len(),
                        );
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");

        let unchecked = desc.with_checked(false);
        let out = emit_checkbox_with_description(1, &unchecked, ControlState::default());
        assert_eq!(out.primitives.len(), counts[0]);
    }
}
