//! 文本块控件（`TextBlock`）。
//!
//! 对齐 WinUI 3 `TextBlock`：提供轻量级单段/只读文本展示，支持主题前景色、
//! 选中/悬停轻反馈表面、键盘焦点环以及 24 态恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 文本块背景反馈圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const BLOCK_RADIUS: f32 = 4.0;
/// 默认正文字号（对齐 WinUI `Body = 14.0`）。
const DEFAULT_FONT_SIZE: f32 = 14.0;
/// 水平内边距（逻辑像素）。
const PADDING_X: f32 = 0.0;

/// 文本块描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct TextBlockDesc {
    /// 控件外框矩形。
    pub rect: Rect,
    /// 展示文本内容。
    pub text: String,
    /// 文本字号（逻辑像素）。
    pub font_size: f32,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl TextBlockDesc {
    /// 创建文本块描述符。
    #[must_use]
    pub fn new(rect: Rect, text: impl Into<String>) -> Self {
        Self {
            rect,
            text: text.into(),
            font_size: DEFAULT_FONT_SIZE,
            z: 100.0,
        }
    }

    /// 设置文本字号（最小钳制为 `1.0`）。
    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size.max(1.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（`"Fluent TextBlock sample"`，字号 `14.0`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Fluent TextBlock sample").with_font_size(DEFAULT_FONT_SIZE)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射文本块图元（不含文本字形塑形）。
#[must_use]
pub fn emit_text_block(node: u64, desc: &TextBlockDesc, state: ControlState) -> WidgetOutput {
    emit_text_block_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射文本块图元，并通过外部字形塑形回调绘制文本内容。
#[must_use]
pub fn emit_text_block_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &TextBlockDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let bg = if disabled {
        Token::NONE
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::HOVER
    } else {
        Token::NONE
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(2);
    let mut payloads = Vec::new();

    primitives.push(surface(desc.rect, BLOCK_RADIUS, bg, base_z));

    let font_size = desc.font_size.max(1.0);
    let origin = Vec2::new(
        desc.rect.origin.x + PADDING_X,
        desc.rect.origin.y,
    );
    let quads = shape(&desc.text, origin, font_size);
    emit_glyphs(
        &quads,
        text_color,
        base_z.saturating_add(1),
        &mut primitives,
        &mut payloads,
    );

    primitives.push(focus_ring(
        desc.rect,
        BLOCK_RADIUS,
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
                    radii: [BLOCK_RADIUS; 4],
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Label, desc.text.clone(), desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::text_block::{emit_text_block, TextBlockDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_expected_text_and_font_size() {
        let desc = TextBlockDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 32.0));
        assert_eq!(desc.text, "Fluent TextBlock sample");
        assert_eq!(desc.font_size, 14.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = TextBlockDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 32.0));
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
                        counts.push(emit_text_block(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
