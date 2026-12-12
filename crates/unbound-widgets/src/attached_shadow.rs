//! 附着卡片阴影容器（`AttachedShadow`）。
//!
//! 对齐 Windows Community Toolkit 8.2 `Shadow` / `AttachedCardShadow`：
//! 为内部悬浮卡片提供可配置模糊半径与圆角的阴影承载层，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 默认阴影卡片圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const DEFAULT_CORNER_RADIUS: f32 = 8.0;
/// 卡片相对外框的留白（确保阴影柔和扩散不被裁切）。
const SHADOW_INSET: f32 = 10.0;
/// 内容标签字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 13.0;

/// 附着卡片阴影容器的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct AttachedShadowDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 附着阴影模糊半径（逻辑像素）。
    pub blur_radius: f32,
    /// 内部卡片圆角半径（规范化到 `0.0 / 4.0 / 8.0`）。
    pub corner_radius: f32,
    /// 悬浮卡片内展示文本。
    pub content_label: String,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl AttachedShadowDesc {
    /// 创建附着卡片阴影容器描述符。
    #[must_use]
    pub fn new(rect: Rect, content_label: impl Into<String>) -> Self {
        Self {
            rect,
            blur_radius: 12.0,
            corner_radius: DEFAULT_CORNER_RADIUS,
            content_label: content_label.into(),
            label: "AttachedShadow".to_owned(),
            z: 710.0,
        }
    }

    /// 设置阴影模糊半径。
    #[must_use]
    pub const fn with_blur_radius(mut self, blur_radius: f32) -> Self {
        self.blur_radius = blur_radius;
        self
    }

    /// 设置卡片圆角半径。
    #[must_use]
    pub const fn with_corner_radius(mut self, corner_radius: f32) -> Self {
        self.corner_radius = corner_radius;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 计算内部悬浮卡片矩形。
    #[must_use]
    pub fn card_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + SHADOW_INSET,
            self.rect.origin.y + SHADOW_INSET,
            (self.rect.width() - SHADOW_INSET * 2.0).max(0.0),
            (self.rect.height() - SHADOW_INSET * 2.0).max(0.0),
        )
    }

    /// 将圆角半径吸附到允许的离散阶梯（`0.0 / 4.0 / 8.0`）。
    #[must_use]
    pub fn snapped_corner_radius(&self) -> f32 {
        if self.corner_radius <= 2.0 {
            0.0
        } else if self.corner_radius <= 6.0 {
            4.0
        } else {
            8.0
        }
    }

    /// 与 WCT 8.2 `AttachedCardShadow` 对齐的默认样例描述符。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Elevated Card")
            .with_blur_radius(12.0)
            .with_corner_radius(8.0)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射附着卡片阴影容器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_attached_shadow(
    node: u64,
    desc: &AttachedShadowDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_attached_shadow_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射附着卡片阴影容器图元，并通过外部字形塑形回调绘制卡片标签。
#[must_use]
pub fn emit_attached_shadow_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &AttachedShadowDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
    let radius = desc.snapped_corner_radius();

    let card_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::OVERLAY_BG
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

    let card_rect = desc.card_rect();
    let effective_blur = if disabled {
        0.0
    } else {
        desc.blur_radius.max(0.0)
    };

    let mut primitives = Vec::with_capacity(2);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        card_rect,
        radius,
        card_bg,
        card_border,
        1.0,
        effective_blur,
        base_z,
    ));

    let origin = Vec2::new(
        card_rect.origin.x + 12.0,
        card_rect.origin.y + (card_rect.height() - LABEL_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.content_label, origin, LABEL_FONT_SIZE);
    emit_glyphs(
        &quads,
        text_color,
        base_z.saturating_add(1),
        &mut primitives,
        &mut payloads,
    );

    primitives.push(focus_ring(
        desc.rect,
        radius,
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
                    radii: [radius; 4],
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

    use crate::attached_shadow::{emit_attached_shadow, AttachedShadowDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_blur_and_corner_radius() {
        let desc = AttachedShadowDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 72.0));
        assert_eq!(desc.blur_radius, 12.0);
        assert_eq!(desc.corner_radius, 8.0);
        assert_eq!(desc.content_label, "Elevated Card");
        assert_eq!(desc.card_rect(), Rect::new(10.0, 10.0, 160.0, 52.0));
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = AttachedShadowDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 72.0));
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
                        counts.push(emit_attached_shadow(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
