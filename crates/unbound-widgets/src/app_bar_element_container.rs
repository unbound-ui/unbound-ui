//! 命令栏元素容器（`AppBarElementContainer`）。
//!
//! 对齐 WinUI 3 `AppBarElementContainer`：将任意非按钮元素封装进 `CommandBar` /
//! `AppBar` 槽位中，采用 `CARD_BG` / `CARD_BORDER` 与 `4.0` 圆角槽位样式，
//! 保持 24 态恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 命令栏槽位圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const SLOT_RADIUS: f32 = 4.0;
/// 槽位文本字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 14.0;
/// 槽位水平内边距（逻辑像素）。
const PADDING_X: f32 = 10.0;

/// 命令栏元素容器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct AppBarElementContainerDesc {
    /// 容器槽位矩形。
    pub rect: Rect,
    /// 容器内展示文本标签。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl AppBarElementContainerDesc {
    /// 创建命令栏元素容器描述符。
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        Self {
            rect,
            label: label.into(),
            z: 100.0,
        }
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（标签 `"Status: Ready"`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Status: Ready")
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射命令栏元素容器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_app_bar_element_container(
    node: u64,
    desc: &AppBarElementContainerDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_app_bar_element_container_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射命令栏元素容器图元，并通过外部字形塑形回调绘制槽位标签。
#[must_use]
pub fn emit_app_bar_element_container_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &AppBarElementContainerDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let slot_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CARD_BG
    };
    let slot_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(2);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        SLOT_RADIUS,
        slot_bg,
        slot_border,
        1.0,
        0.0,
        base_z,
    ));

    let origin = Vec2::new(
        desc.rect.origin.x + PADDING_X,
        desc.rect.origin.y + (desc.rect.height() - LABEL_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.label, origin, LABEL_FONT_SIZE);
    emit_glyphs(
        &quads,
        text_color,
        base_z.saturating_add(1),
        &mut primitives,
        &mut payloads,
    );

    primitives.push(focus_ring(
        desc.rect,
        SLOT_RADIUS,
        Token::FOCUS_RING,
        2.0,
        base_z.saturating_add(2),
        state.focused && !disabled,
    ));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [SLOT_RADIUS; 4],
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Group, desc.label.clone(), desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::app_bar_element_container::{
        emit_app_bar_element_container, AppBarElementContainerDesc,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn idle_slot_uses_card_bg_and_card_border() {
        let desc = AppBarElementContainerDesc::default_parity(Rect::new(0.0, 0.0, 140.0, 36.0));
        assert_eq!(desc.label, "Status: Ready");
        let output = emit_app_bar_element_container(1, &desc, ControlState::default());
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            u32::from(Token::CARD_BG.raw())
        );
        assert_eq!(
            output.primitives[0].border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = AppBarElementContainerDesc::default_parity(Rect::new(0.0, 0.0, 140.0, 36.0));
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
                            emit_app_bar_element_container(1, &desc, state)
                                .primitives
                                .len(),
                        );
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
