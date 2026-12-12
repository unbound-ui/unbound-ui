//! 组合视觉管线预览原语（`PipelineVisual`）。
//!
//! 对齐 Windows Community Toolkit 8.2 `PipelineVisual`：
//! 将多阶段着色器/合成节点（如 `Source -> Blur -> Blend`）以水平链路图呈现，
//! 并在 24 态下维持恒定图元数。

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
/// 管线节点圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const NODE_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 8.0;
/// 节点间连线间隙（逻辑像素）。
const LINK_GAP: f32 = 12.0;
/// 节点标签字号（逻辑像素）。
const STAGE_FONT_SIZE: f32 = 11.0;

/// 视觉管线中的单个处理阶段节点。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineStage {
    /// 阶段名称。
    pub name: String,
}

impl PipelineStage {
    /// 创建一个视觉管线阶段节点。
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

/// 组合视觉管线预览原语描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct PipelineVisualDesc {
    /// 管线预览外框矩形。
    pub rect: Rect,
    /// 管线阶段节点列表。
    pub stages: Vec<PipelineStage>,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl PipelineVisualDesc {
    /// 创建组合视觉管线预览原语描述符。
    #[must_use]
    pub fn new(rect: Rect, stages: Vec<PipelineStage>) -> Self {
        Self {
            rect,
            stages,
            label: "PipelineVisual".to_owned(),
            z: 710.0,
        }
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 求解各阶段节点的矩形布局列表。
    #[must_use]
    pub fn stage_rects(&self) -> Vec<Rect> {
        let count = self.stages.len();
        if count == 0 {
            return Vec::new();
        }
        let inner_x = self.rect.origin.x + PANEL_PADDING;
        let inner_y = self.rect.origin.y + PANEL_PADDING;
        let inner_w = (self.rect.width() - PANEL_PADDING * 2.0).max(0.0);
        let inner_h = (self.rect.height() - PANEL_PADDING * 2.0).max(0.0);
        let total_gap = LINK_GAP * count.saturating_sub(1) as f32;
        let node_w = ((inner_w - total_gap) / count as f32).max(0.0);
        let node_h = inner_h.min(30.0);
        let ny = inner_y + (inner_h - node_h).max(0.0) * 0.5;

        (0..count)
            .map(|idx| Rect::new(inner_x + idx as f32 * (node_w + LINK_GAP), ny, node_w, node_h))
            .collect()
    }

    /// 与 WCT 8.2 `PipelineVisual` 对齐的默认样例描述符（`["Source", "Blur", "Blend"]`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                PipelineStage::new("Source"),
                PipelineStage::new("Blur"),
                PipelineStage::new("Blend"),
            ],
        )
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射组合视觉管线预览原语图元（不含文本字形塑形）。
#[must_use]
pub fn emit_pipeline_visual(
    node: u64,
    desc: &PipelineVisualDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_pipeline_visual_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射组合视觉管线预览原语图元，并通过外部字形塑形回调绘制各阶段名称。
#[must_use]
pub fn emit_pipeline_visual_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &PipelineVisualDesc,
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
    let node_bg = if disabled {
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
    let node_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::CONTROL_STROKE
    };
    let link_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::PRIMARY
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let rects = desc.stage_rects();
    let link_count = rects.len().saturating_sub(1);
    let mut primitives = Vec::with_capacity(2 + rects.len() + link_count);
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
    let text_z = base_z.saturating_add(2);

    for pair in rects.windows(2) {
        let left = pair[0];
        let right = pair[1];
        let y = left.origin.y + left.height() * 0.5;
        curve_stroke(
            [left.origin.x + left.width(), y],
            [right.origin.x, y],
            1.5,
            link_color,
            layer_z,
            &mut primitives,
            &mut payloads,
        );
    }

    for (stage, rect) in desc.stages.iter().zip(rects.iter()) {
        primitives.push(outlined(
            *rect,
            NODE_RADIUS,
            node_bg,
            node_border,
            1.0,
            0.0,
            layer_z,
        ));
        let origin = Vec2::new(
            rect.origin.x + 6.0,
            rect.origin.y + (rect.height() - STAGE_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&stage.name, origin, STAGE_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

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

    use crate::pipeline_visual::{emit_pipeline_visual, PipelineVisualDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_connects_three_pipeline_stages() {
        let desc = PipelineVisualDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 64.0));
        let rects = desc.stage_rects();
        assert_eq!(rects.len(), 3);
        assert!(rects[1].origin.x > rects[0].origin.x + rects[0].width());
        assert!(rects[2].origin.x > rects[1].origin.x + rects[1].width());
        let output = emit_pipeline_visual(1, &desc, ControlState::default());
        assert_eq!(output.payloads.len(), 2);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = PipelineVisualDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 64.0));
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
                        counts.push(emit_pipeline_visual(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
