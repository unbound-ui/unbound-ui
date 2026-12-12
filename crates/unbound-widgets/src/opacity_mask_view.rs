//! 不透明度遮罩视图容器（`OpacityMaskView`）。
//!
//! 对齐 WCT Labs `OpacityMaskView`：在内容卡片之上叠加线性透明度遮罩渐变条，
//! 并展示内容标签，在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, gradient_surface, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 内部遮罩内容槽圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const INNER_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 8.0;
/// 内容标签字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 13.0;

/// 不透明度遮罩视图容器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct OpacityMaskViewDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 遮罩承载的内容标签文本。
    pub content_label: String,
    /// 遮罩不透明度强度（`0.0..=1.0`）。
    pub mask_opacity: f32,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl OpacityMaskViewDesc {
    /// 创建不透明度遮罩视图容器描述符。
    #[must_use]
    pub fn new(rect: Rect, content_label: impl Into<String>) -> Self {
        Self {
            rect,
            content_label: content_label.into(),
            mask_opacity: 0.85,
            label: "OpacityMaskView".to_owned(),
            z: 710.0,
        }
    }

    /// 设置遮罩不透明度强度（自动钳制到 `0.0..=1.0`）。
    #[must_use]
    pub fn with_mask_opacity(mut self, mask_opacity: f32) -> Self {
        self.mask_opacity = mask_opacity.clamp(0.0, 1.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 计算内部内容槽矩形。
    #[must_use]
    pub fn inner_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + PANEL_PADDING,
            self.rect.origin.y + PANEL_PADDING,
            (self.rect.width() - PANEL_PADDING * 2.0).max(0.0),
            (self.rect.height() - PANEL_PADDING * 2.0).max(0.0),
        )
    }

    /// 与 WCT Labs `OpacityMaskView` 对齐的默认样例描述符（`"Masked Content"`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Masked Content").with_mask_opacity(0.85)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射不透明度遮罩视图容器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_opacity_mask_view(
    node: u64,
    desc: &OpacityMaskViewDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_opacity_mask_view_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射不透明度遮罩视图容器图元，并通过外部字形塑形回调绘制内容标签。
#[must_use]
pub fn emit_opacity_mask_view_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &OpacityMaskViewDesc,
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
    let mask_start = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else if hovered {
        Token::PRIMARY_HOVER
    } else {
        Token::PRIMARY_SOFT
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let inner = desc.inner_rect();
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

    // 水平线性透明度遮罩渐变条（左实右透）。
    let mask_end_u = desc.mask_opacity.clamp(0.2, 1.0);
    gradient_surface(
        inner,
        INNER_RADIUS,
        [0.0, 0.5],
        [mask_end_u, 0.5],
        mask_start,
        Token::NONE,
        Token::CONTROL_STROKE_SUBTLE,
        1.0,
        base_z.saturating_add(1),
        &mut primitives,
        &mut payloads,
    );

    let origin = Vec2::new(
        inner.origin.x + 10.0,
        inner.origin.y + (inner.height() - LABEL_FONT_SIZE).max(0.0) * 0.5,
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

    use crate::opacity_mask_view::{emit_opacity_mask_view, OpacityMaskViewDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_masked_content_and_opacity() {
        let desc = OpacityMaskViewDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 72.0));
        assert_eq!(desc.content_label, "Masked Content");
        assert!((desc.mask_opacity - 0.85).abs() < f32::EPSILON);
        assert_eq!(desc.inner_rect(), Rect::new(8.0, 8.0, 164.0, 56.0));
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = OpacityMaskViewDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 72.0));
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
                        counts.push(emit_opacity_mask_view(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
