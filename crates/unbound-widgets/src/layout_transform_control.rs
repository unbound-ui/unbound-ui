//! 布局变换容器（`LayoutTransformControl`）。
//!
//! 对齐 Windows Community Toolkit 8.2 `LayoutTransformControl`：
//! 按旋转角度与 X/Y 缩放因子计算变换后包围盒并在容器内居中呈现，在 24 态下维持恒定图元数。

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
/// 内部变换内容卡片圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const CONTENT_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 8.0;
/// 内容标签字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 13.0;

/// 布局变换容器的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutTransformControlDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 顺时针旋转角度（度）。
    pub angle_degrees: f32,
    /// 水平缩放因子。
    pub scale_x: f32,
    /// 垂直缩放因子。
    pub scale_y: f32,
    /// 内部展示文本。
    pub content_label: String,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl LayoutTransformControlDesc {
    /// 创建指定外框与内容文本的布局变换容器描述符。
    #[must_use]
    pub fn new(rect: Rect, content_label: impl Into<String>) -> Self {
        Self {
            rect,
            angle_degrees: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            content_label: content_label.into(),
            label: "LayoutTransformControl".to_owned(),
            z: 710.0,
        }
    }

    /// 设置旋转角度（度）。
    #[must_use]
    pub const fn with_angle(mut self, angle_degrees: f32) -> Self {
        self.angle_degrees = angle_degrees;
        self
    }

    /// 设置水平与垂直缩放因子。
    #[must_use]
    pub const fn with_scale(mut self, scale_x: f32, scale_y: f32) -> Self {
        self.scale_x = scale_x;
        self.scale_y = scale_y;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 计算应用缩放与旋转后的内容包围盒（居中对齐并钳制在容器内边距范围之内）。
    #[must_use]
    pub fn transformed_content_rect(&self) -> Rect {
        let avail_w = (self.rect.width() - PANEL_PADDING * 2.0).max(0.0);
        let avail_h = (self.rect.height() - PANEL_PADDING * 2.0).max(0.0);
        let base_w = avail_w * self.scale_x.abs().clamp(0.1, 2.0);
        let base_h = avail_h * self.scale_y.abs().clamp(0.1, 2.0);
        let rad = self.angle_degrees.to_radians();
        let cos_a = rad.cos().abs();
        let sin_a = rad.sin().abs();
        let rot_w = (base_w * cos_a + base_h * sin_a).min(avail_w);
        let rot_h = (base_w * sin_a + base_h * cos_a).min(avail_h);
        Rect::new(
            self.rect.origin.x + (self.rect.width() - rot_w) * 0.5,
            self.rect.origin.y + (self.rect.height() - rot_h) * 0.5,
            rot_w,
            rot_h,
        )
    }

    /// 与 WinUI 3 WCT `LayoutTransformControl` 对齐的默认样例描述符。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Transform")
            .with_angle(0.0)
            .with_scale(1.0, 1.0)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射布局变换容器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_layout_transform_control(
    node: u64,
    desc: &LayoutTransformControlDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_layout_transform_control_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射布局变换容器图元，并通过外部字形塑形回调绘制内容文本。
#[must_use]
pub fn emit_layout_transform_control_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &LayoutTransformControlDesc,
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
    let inner_bg = if disabled {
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
    let inner_border = if disabled {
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

    let content_rect = desc.transformed_content_rect();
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
    primitives.push(outlined(
        content_rect,
        CONTENT_RADIUS,
        inner_bg,
        inner_border,
        1.0,
        0.0,
        base_z.saturating_add(1),
    ));

    let origin = Vec2::new(
        content_rect.origin.x + 10.0,
        content_rect.origin.y + (content_rect.height() - LABEL_FONT_SIZE).max(0.0) * 0.5,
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

    use crate::layout_transform_control::{
        emit_layout_transform_control, LayoutTransformControlDesc,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn transformed_content_rect_respects_scale_and_bounds() {
        let desc = LayoutTransformControlDesc::default_parity(Rect::new(0.0, 0.0, 160.0, 64.0));
        let identity = desc.transformed_content_rect();
        assert_eq!(identity.width(), 144.0);
        assert_eq!(identity.height(), 48.0);

        let scaled = desc.with_scale(0.5, 0.5).transformed_content_rect();
        assert_eq!(scaled.width(), 72.0);
        assert_eq!(scaled.height(), 24.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = LayoutTransformControlDesc::default_parity(Rect::new(0.0, 0.0, 160.0, 64.0));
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
                            emit_layout_transform_control(1, &desc, state)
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
