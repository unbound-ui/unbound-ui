//! 过渡动画编排预览原语（`TransitionHelper`）。
//!
//! 对齐 WCT Labs `TransitionHelper`：可视化展示源态、目标态与按 `progress` 插值的中间态卡片
//! 以及运动轨迹线，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, focus_ring, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 状态节点卡片圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const NODE_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 8.0;
/// 状态卡片宽度（逻辑像素）。
const NODE_WIDTH: f32 = 44.0;
/// 状态卡片高度（逻辑像素）。
const NODE_HEIGHT: f32 = 28.0;
/// 标签字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 11.0;

/// 过渡动画编排预览原语描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct TransitionHelperDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 源状态标签。
    pub source_label: String,
    /// 目标状态标签。
    pub target_label: String,
    /// 过渡插值进度（`0.0..=1.0`）。
    pub progress: f32,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl TransitionHelperDesc {
    /// 创建过渡动画编排预览原语描述符。
    #[must_use]
    pub fn new(rect: Rect, source_label: impl Into<String>, target_label: impl Into<String>) -> Self {
        Self {
            rect,
            source_label: source_label.into(),
            target_label: target_label.into(),
            progress: 0.5,
            label: "TransitionHelper".to_owned(),
            z: 710.0,
        }
    }

    /// 设置过渡插值进度（自动钳制到 `0.0..=1.0`）。
    #[must_use]
    pub fn with_progress(mut self, progress: f32) -> Self {
        self.progress = progress.clamp(0.0, 1.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 求解 `(source_rect, active_rect, target_rect)` 三态矩形。
    #[must_use]
    pub fn state_rects(&self) -> (Rect, Rect, Rect) {
        let inner_x = self.rect.origin.x + PANEL_PADDING;
        let inner_w = (self.rect.width() - PANEL_PADDING * 2.0).max(0.0);
        let node_w = NODE_WIDTH.min(inner_w * 0.35);
        let node_h = NODE_HEIGHT.min((self.rect.height() - PANEL_PADDING * 2.0).max(0.0));
        let y = self.rect.origin.y + (self.rect.height() - node_h).max(0.0) * 0.5;
        let src_x = inner_x;
        let dst_x = (inner_x + inner_w - node_w).max(src_x);
        let t = self.progress.clamp(0.0, 1.0);
        let mid_x = src_x + (dst_x - src_x) * t;
        (
            Rect::new(src_x, y, node_w, node_h),
            Rect::new(mid_x, y, node_w, node_h),
            Rect::new(dst_x, y, node_w, node_h),
        )
    }

    /// 与 WCT Labs `TransitionHelper` 对齐的默认样例描述符（进度 `0.5`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "From", "To").with_progress(0.5)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射过渡动画编排预览图元（不含文本字形塑形）。
#[must_use]
pub fn emit_transition_helper(
    node: u64,
    desc: &TransitionHelperDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_transition_helper_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射过渡动画编排预览图元，并通过外部字形塑形回调绘制源/目标标签。
#[must_use]
pub fn emit_transition_helper_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &TransitionHelperDesc,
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
    let endpoint_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CONTROL_FILL
    };
    let endpoint_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    let active_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else if hovered {
        Token::PRIMARY_HOVER
    } else {
        Token::PRIMARY_SOFT
    };
    let active_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::PRIMARY
    };
    let track_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::OUTLINE_STRONG
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let (src_rect, mid_rect, dst_rect) = desc.state_rects();
    let mut primitives = Vec::with_capacity(6);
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

    let layer_z = base_z.saturating_add(1);
    let mid_z = base_z.saturating_add(2);
    let text_z = base_z.saturating_add(3);

    // 源到目标的运动轨迹引导线。
    let track_y = src_rect.origin.y + src_rect.height() * 0.5;
    curve_stroke(
        [src_rect.origin.x + src_rect.width(), track_y],
        [dst_rect.origin.x, track_y],
        1.5,
        track_color,
        layer_z,
        &mut primitives,
        &mut payloads,
    );

    primitives.push(outlined(
        src_rect,
        NODE_RADIUS,
        endpoint_bg,
        endpoint_border,
        1.0,
        0.0,
        layer_z,
    ));
    primitives.push(outlined(
        dst_rect,
        NODE_RADIUS,
        endpoint_bg,
        endpoint_border,
        1.0,
        0.0,
        layer_z,
    ));
    primitives.push(outlined(
        mid_rect,
        NODE_RADIUS,
        active_bg,
        active_border,
        1.5,
        0.0,
        mid_z,
    ));

    let src_origin = Vec2::new(
        src_rect.origin.x + 6.0,
        src_rect.origin.y + (src_rect.height() - LABEL_FONT_SIZE).max(0.0) * 0.5,
    );
    let src_quads = shape(&desc.source_label, src_origin, LABEL_FONT_SIZE);
    emit_glyphs(&src_quads, text_color, text_z, &mut primitives, &mut payloads);

    let dst_origin = Vec2::new(
        dst_rect.origin.x + 6.0,
        dst_rect.origin.y + (dst_rect.height() - LABEL_FONT_SIZE).max(0.0) * 0.5,
    );
    let dst_quads = shape(&desc.target_label, dst_origin, LABEL_FONT_SIZE);
    emit_glyphs(&dst_quads, text_color, text_z, &mut primitives, &mut payloads);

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

    use crate::transition_helper::{emit_transition_helper, TransitionHelperDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_places_active_node_at_midpoint() {
        let desc = TransitionHelperDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 64.0));
        let (src, mid, dst) = desc.state_rects();
        assert!((desc.progress - 0.5).abs() < f32::EPSILON);
        assert!((mid.origin.x - (src.origin.x + dst.origin.x) * 0.5).abs() < 0.01);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = TransitionHelperDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 64.0));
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
                        counts.push(emit_transition_helper(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
