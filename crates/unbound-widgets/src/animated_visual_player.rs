//! 矢量动画播放器（`AnimatedVisualPlayer`）。
//!
//! 对齐 WinUI 3 `AnimatedVisualPlayer`：以 `CARD_BG`/`CARD_BORDER` 承载静止矢量首帧几何
//! 与底部进度指示条，并在 24 态下维持恒定图元数。

use std::f32::consts::TAU;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{
    arc_stroke, curve_stroke, focus_ring, glyphs as emit_glyphs, outlined, surface,
};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 内部进度条圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const BAR_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 8.0;
/// 进度条高度（逻辑像素）。
const PROGRESS_HEIGHT: f32 = 4.0;
/// 标签字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 12.0;

/// 矢量动画播放器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct AnimatedVisualPlayerDesc {
    /// 播放器外框矩形。
    pub rect: Rect,
    /// 动画源展示标签。
    pub label: String,
    /// 当前播放进度比例（`0.0..=1.0`）。
    pub progress: f32,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl AnimatedVisualPlayerDesc {
    /// 创建矢量动画播放器描述符。
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        Self {
            rect,
            label: label.into(),
            progress: 0.25,
            z: 100.0,
        }
    }

    /// 设置动画播放进度（自动钳制到 `0.0..=1.0`）。
    #[must_use]
    pub fn with_progress(mut self, progress: f32) -> Self {
        self.progress = progress.clamp(0.0, 1.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（`"Lottie Frame"`，进度 `25%`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Lottie Frame").with_progress(0.25)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射矢量动画播放器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_animated_visual_player(
    node: u64,
    desc: &AnimatedVisualPlayerDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_animated_visual_player_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射矢量动画播放器图元，并通过外部字形塑形回调绘制动画源标签。
#[must_use]
pub fn emit_animated_visual_player_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &AnimatedVisualPlayerDesc,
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
    let vector_color = if disabled {
        Token::TEXT_DISABLED
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else if hovered {
        Token::PRIMARY_HOVER
    } else {
        Token::PRIMARY
    };
    let track_bg = if disabled {
        Token::SLIDER_TRACK_DISABLED
    } else {
        Token::CONTROL_TRACK
    };
    let fill_bg = if disabled {
        Token::SLIDER_FILL_DISABLED
    } else {
        Token::PRIMARY
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(8);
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

    let inner_w = (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0);
    let stage_h = (desc.rect.height() - PANEL_PADDING * 2.0 - PROGRESS_HEIGHT - 8.0).max(0.0);
    let cx = desc.rect.origin.x + desc.rect.width() * 0.5;
    let cy = desc.rect.origin.y + PANEL_PADDING + stage_h * 0.5;
    let radius = (inner_w.min(stage_h) * 0.28).max(8.0);
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    // 静止矢量首帧几何：外圆弧 + 内交叉矢量折线。
    arc_stroke(
        [cx, cy],
        radius,
        0.0,
        TAU * 0.78,
        2.0,
        vector_color,
        1.0,
        layer_z,
        &mut primitives,
        &mut payloads,
    );
    let diag = radius * 0.5;
    curve_stroke(
        [cx - diag, cy],
        [cx, cy - diag],
        1.75,
        vector_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [cx, cy - diag],
        [cx + diag, cy],
        1.75,
        vector_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [cx + diag, cy],
        [cx, cy + diag],
        1.75,
        vector_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let label_origin = Vec2::new(
        desc.rect.origin.x + PANEL_PADDING,
        desc.rect.origin.y + PANEL_PADDING,
    );
    let quads = shape(&desc.label, label_origin, LABEL_FONT_SIZE);
    emit_glyphs(&quads, text_color, glyph_z, &mut primitives, &mut payloads);

    let bar_x = desc.rect.origin.x + PANEL_PADDING;
    let bar_y = desc.rect.origin.y + desc.rect.height() - PANEL_PADDING - PROGRESS_HEIGHT;
    primitives.push(surface(
        Rect::new(bar_x, bar_y, inner_w, PROGRESS_HEIGHT),
        BAR_RADIUS,
        track_bg,
        layer_z,
    ));
    let ratio = desc.progress.clamp(0.0, 1.0);
    primitives.push(surface(
        Rect::new(bar_x, bar_y, inner_w * ratio, PROGRESS_HEIGHT),
        BAR_RADIUS,
        fill_bg,
        glyph_z,
    ));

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
        a11y: Some(A11yNode::new(Role::Group, desc.label.clone(), desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::animated_visual_player::{emit_animated_visual_player, AnimatedVisualPlayerDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_label_and_progress() {
        let desc = AnimatedVisualPlayerDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 120.0));
        assert_eq!(desc.label, "Lottie Frame");
        assert!((desc.progress - 0.25).abs() < f32::EPSILON);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = AnimatedVisualPlayerDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 120.0));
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
                            emit_animated_visual_player(1, &desc, state)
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
