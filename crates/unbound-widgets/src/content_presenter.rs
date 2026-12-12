//! 内容呈现器（`ContentPresenter`）。
//!
//! 对齐 WinUI 3 `ContentPresenter`：为控件模板中的内容槽提供统一的内边距排版、
//! 背景表面、状态边框与文本内容呈现。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 内部内容槽圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const SLOT_RADIUS: f32 = 4.0;
/// 正文内容字号（对齐 WinUI `Body = 14.0`）。
const CONTENT_FONT_SIZE: f32 = 14.0;

/// 内容呈现器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ContentPresenterDesc {
    /// 呈现器外框矩形。
    pub rect: Rect,
    /// 呈现的文本内容。
    pub content_text: String,
    /// 水平内边距（逻辑像素）。
    pub padding_x: f32,
    /// 垂直内边距（逻辑像素）。
    pub padding_y: f32,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl ContentPresenterDesc {
    /// 创建内容呈现器描述符。
    #[must_use]
    pub fn new(rect: Rect, content_text: impl Into<String>) -> Self {
        Self {
            rect,
            content_text: content_text.into(),
            padding_x: 12.0,
            padding_y: 8.0,
            z: 100.0,
        }
    }

    /// 设置水平与垂直内边距。
    #[must_use]
    pub fn with_padding(mut self, padding_x: f32, padding_y: f32) -> Self {
        self.padding_x = padding_x.max(0.0);
        self.padding_y = padding_y.max(0.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 计算扣除内边距后的内部内容槽矩形。
    #[must_use]
    pub fn content_rect(&self) -> Rect {
        let px = self.padding_x.max(0.0);
        let py = self.padding_y.max(0.0);
        Rect::new(
            self.rect.origin.x + px,
            self.rect.origin.y + py,
            (self.rect.width() - px * 2.0).max(0.0),
            (self.rect.height() - py * 2.0).max(0.0),
        )
    }

    /// 构造标准对等展示示例（`"Presented Content"`，内边距 `12.0 / 8.0`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Presented Content").with_padding(12.0, 8.0)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射内容呈现器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_content_presenter(
    node: u64,
    desc: &ContentPresenterDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_content_presenter_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射内容呈现器图元，并通过外部字形塑形回调绘制呈现文本。
#[must_use]
pub fn emit_content_presenter_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ContentPresenterDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let panel_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let panel_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };

    let slot_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let slot_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::CONTROL_STROKE
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let slot_rect = desc.content_rect();
    let mut primitives = Vec::with_capacity(3);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        PANEL_RADIUS,
        panel_bg,
        panel_border,
        1.0,
        0.0,
        base_z,
    ));

    let _ = (slot_bg, slot_border);
    primitives.push(outlined(
        slot_rect,
        SLOT_RADIUS,
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        base_z.saturating_add(1),
    ));

    let origin = Vec2::new(
        slot_rect.origin.x,
        slot_rect.origin.y
            + ((slot_rect.height() - CONTENT_FONT_SIZE).max(0.0) * 0.5 - 2.0).max(0.0),
    );
    let quads = shape(&desc.content_text, origin, CONTENT_FONT_SIZE);
    emit_glyphs(
        &quads,
        text_color,
        base_z.saturating_add(2),
        &mut primitives,
        &mut payloads,
    );

    primitives.push(focus_ring(
        desc.rect,
        PANEL_RADIUS,
        Token::FOCUS_RING,
        2.0,
        base_z.saturating_add(3),
        state.focused && !disabled,
    ));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [PANEL_RADIUS; 4],
                },
            )
        }),
        a11y: Some(
            A11yNode::new(Role::Group, desc.content_text.clone(), desc.rect).disabled(disabled),
        ),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::content_presenter::{emit_content_presenter, ContentPresenterDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn content_rect_respects_padding() {
        let desc = ContentPresenterDesc::default_parity(Rect::new(10.0, 20.0, 200.0, 60.0));
        let inner = desc.content_rect();
        assert_eq!(inner.origin.x, 22.0);
        assert_eq!(inner.origin.y, 28.0);
        assert_eq!(inner.width(), 176.0);
        assert_eq!(inner.height(), 44.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = ContentPresenterDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 60.0));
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
                        counts.push(emit_content_presenter(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
