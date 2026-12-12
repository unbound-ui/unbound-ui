//! Lottie 矢量动画数据源原语（`LottieVisualSource`）。
//!
//! 对齐 WinUI 3 `LottieVisualSource`（归类为 `InternalPrimitive`）：
//! 以关键帧曲线与节点标记呈现矢量动画数据源摘要，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, focus_ring, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器与关键帧节点圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const CARD_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 8.0;
/// 标签字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 12.0;

/// Lottie 矢量动画数据源原语描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct LottieVisualSourceDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 动画资源标识符或名称。
    pub source_name: String,
    /// 总帧数元数据。
    pub frame_count: u32,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl LottieVisualSourceDesc {
    /// 创建 Lottie 矢量动画数据源原语描述符。
    #[must_use]
    pub fn new(rect: Rect, source_name: impl Into<String>, frame_count: u32) -> Self {
        Self {
            rect,
            source_name: source_name.into(),
            frame_count: frame_count.max(1),
            z: 100.0,
        }
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（`"lottie_source.json"`，60 帧）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "lottie_source.json", 60)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射 Lottie 矢量动画数据源原语图元（不含文本字形塑形）。
#[must_use]
pub fn emit_lottie_visual_source(
    node: u64,
    desc: &LottieVisualSourceDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_lottie_visual_source_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射 Lottie 矢量动画数据源原语图元，并通过外部字形塑形回调绘制资源名文本。
#[must_use]
pub fn emit_lottie_visual_source_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &LottieVisualSourceDesc,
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
    let curve_color = if disabled {
        Token::TEXT_DISABLED
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else {
        Token::PRIMARY
    };
    let node_color = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else {
        Token::ACCENT
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(8);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        CARD_RADIUS,
        panel_bg,
        panel_border,
        1.0,
        0.0,
        base_z,
    ));

    let inner_x = desc.rect.origin.x + PANEL_PADDING;
    let inner_y = desc.rect.origin.y + PANEL_PADDING;
    let inner_w = (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0);
    let inner_h = (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0);
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    let quads = shape(&desc.source_name, Vec2::new(inner_x, inner_y), LABEL_FONT_SIZE);
    emit_glyphs(&quads, text_color, glyph_z, &mut primitives, &mut payloads);

    // 关键帧时间轴与两条缓动折线段。
    let p0 = [inner_x + 4.0, inner_y + inner_h - 8.0];
    let p1 = [inner_x + inner_w * 0.5, inner_y + inner_h * 0.48];
    let p2 = [inner_x + inner_w - 4.0, inner_y + inner_h - 16.0];
    curve_stroke(
        p0,
        p1,
        1.75,
        curve_color,
        layer_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        p1,
        p2,
        1.75,
        curve_color,
        layer_z,
        &mut primitives,
        &mut payloads,
    );

    for pt in [p0, p1, p2] {
        primitives.push(surface(
            Rect::new(pt[0] - 3.0, pt[1] - 3.0, 6.0, 6.0),
            CARD_RADIUS,
            node_color,
            glyph_z,
        ));
    }

    primitives.push(focus_ring(
        desc.rect,
        CARD_RADIUS,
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
                    radii: [CARD_RADIUS; 4],
                },
            )
        }),
        a11y: Some(
            A11yNode::new(Role::Group, desc.source_name.clone(), desc.rect).disabled(disabled),
        ),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::lottie_visual_source::{emit_lottie_visual_source, LottieVisualSourceDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_source_metadata() {
        let desc = LottieVisualSourceDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 88.0));
        assert_eq!(desc.source_name, "lottie_source.json");
        assert_eq!(desc.frame_count, 60);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = LottieVisualSourceDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 88.0));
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
                            emit_lottie_visual_source(1, &desc, state)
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
