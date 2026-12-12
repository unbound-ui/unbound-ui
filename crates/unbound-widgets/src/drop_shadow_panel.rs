//! 投影面板容器（`DropShadowPanel`）。
//!
//! 对齐 WCT `DropShadowPanel`：提供可配置模糊半径与 X/Y 偏移的投影层及前景卡片，
//! 并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 前景卡片与投影圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 卡片内缩留白（逻辑像素）。
const SHADOW_INSET: f32 = 8.0;
/// 卡片文本字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 13.0;

/// 投影面板容器的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct DropShadowPanelDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 阴影模糊半径（逻辑像素）。
    pub blur_radius: f32,
    /// 阴影水平偏移量（逻辑像素）。
    pub offset_x: f32,
    /// 阴影垂直偏移量（逻辑像素）。
    pub offset_y: f32,
    /// 内部卡片展示文本。
    pub content_label: String,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl DropShadowPanelDesc {
    /// 创建投影面板容器描述符。
    #[must_use]
    pub fn new(rect: Rect, content_label: impl Into<String>) -> Self {
        Self {
            rect,
            blur_radius: 10.0,
            offset_x: 0.0,
            offset_y: 4.0,
            content_label: content_label.into(),
            label: "DropShadowPanel".to_owned(),
            z: 710.0,
        }
    }

    /// 设置阴影模糊半径。
    #[must_use]
    pub const fn with_blur_radius(mut self, blur_radius: f32) -> Self {
        self.blur_radius = blur_radius;
        self
    }

    /// 设置阴影水平与垂直偏移量。
    #[must_use]
    pub const fn with_offset(mut self, offset_x: f32, offset_y: f32) -> Self {
        self.offset_x = offset_x;
        self.offset_y = offset_y;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 计算前景卡片矩形与偏移后的投影底层矩形。
    #[must_use]
    pub fn card_and_shadow_rects(&self) -> (Rect, Rect) {
        let card = Rect::new(
            self.rect.origin.x + SHADOW_INSET,
            self.rect.origin.y + SHADOW_INSET,
            (self.rect.width() - SHADOW_INSET * 2.0).max(0.0),
            (self.rect.height() - SHADOW_INSET * 2.0).max(0.0),
        );
        let shadow = Rect::new(
            card.origin.x + self.offset_x,
            card.origin.y + self.offset_y,
            card.width(),
            card.height(),
        );
        (card, shadow)
    }

    /// 与 WCT `DropShadowPanel` 对齐的默认样例描述符（`"DropShadow"`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "DropShadow")
            .with_blur_radius(10.0)
            .with_offset(0.0, 4.0)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射投影面板容器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_drop_shadow_panel(
    node: u64,
    desc: &DropShadowPanelDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_drop_shadow_panel_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射投影面板容器图元，并通过外部字形塑形回调绘制卡片文本。
#[must_use]
pub fn emit_drop_shadow_panel_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &DropShadowPanelDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let shadow_token = if disabled {
        Token::NONE
    } else {
        Token::SHADOW
    };
    let card_bg = if disabled {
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
    let card_border = if disabled {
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

    let (card_rect, shadow_rect) = desc.card_and_shadow_rects();
    let effective_blur = if disabled {
        0.0
    } else {
        desc.blur_radius.max(0.0)
    };

    let mut primitives = Vec::with_capacity(3);
    let mut payloads = Vec::new();

    // 偏移投影底层与前景卡片。
    primitives.push(surface(shadow_rect, PANEL_RADIUS, shadow_token, base_z));
    primitives.push(outlined(
        card_rect,
        PANEL_RADIUS,
        card_bg,
        card_border,
        1.0,
        effective_blur,
        base_z.saturating_add(1),
    ));

    let origin = Vec2::new(
        card_rect.origin.x + 12.0,
        card_rect.origin.y + (card_rect.height() - LABEL_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.content_label, origin, LABEL_FONT_SIZE);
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
        base_z.saturating_add(4),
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
        a11y: Some(A11yNode::new(Role::Group, desc.label.clone(), desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::drop_shadow_panel::{emit_drop_shadow_panel, DropShadowPanelDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_applies_shadow_offset() {
        let desc = DropShadowPanelDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 72.0));
        let (card, shadow) = desc.card_and_shadow_rects();
        assert_eq!(desc.content_label, "DropShadow");
        assert_eq!(shadow.origin.x - card.origin.x, 0.0);
        assert_eq!(shadow.origin.y - card.origin.y, 4.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = DropShadowPanelDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 72.0));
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
                        counts.push(emit_drop_shadow_panel(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
