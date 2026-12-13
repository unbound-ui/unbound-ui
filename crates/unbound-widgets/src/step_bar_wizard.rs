//! 步骤条与向导内容容器（`StepBarWizard`）。
//!
//! 对齐 DevWinUI `StepBar / MorphingWizard`：顶部展示多步骤进度指示节点与连接线，
//! 下方呈现当前步骤的向导内容卡片，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 步骤节点与向导内容槽圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const INNER_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 8.0;
/// 顶部步骤栏高度（逻辑像素）。
const STEP_BAR_HEIGHT: f32 = 28.0;
/// 步骤节点尺寸（逻辑像素）。
const NODE_SIZE: f32 = 16.0;
/// 步骤与正文文本字号（逻辑像素）。
const TEXT_FONT_SIZE: f32 = 11.0;

/// 步骤条向导容器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct StepBarWizardDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 步骤标题列表。
    pub steps: Vec<String>,
    /// 当前激活步骤索引（0-based）。
    pub active_step: usize,
    /// 向导内容区说明文本。
    pub content_text: String,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl StepBarWizardDesc {
    /// 创建步骤条向导容器描述符。
    #[must_use]
    pub fn new(rect: Rect, steps: Vec<String>, active_step: usize) -> Self {
        Self {
            rect,
            steps,
            active_step,
            content_text: "Configure step options".to_owned(),
            label: "StepBarWizard".to_owned(),
            z: 710.0,
        }
    }

    /// 设置当前激活步骤索引。
    #[must_use]
    pub const fn with_active_step(mut self, active_step: usize) -> Self {
        self.active_step = active_step;
        self
    }

    /// 设置向导内容区文本。
    #[must_use]
    pub fn with_content_text(mut self, content_text: impl Into<String>) -> Self {
        self.content_text = content_text.into();
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 返回钳制后的当前激活步骤索引。
    #[must_use]
    pub fn resolved_active_step(&self) -> usize {
        if self.steps.is_empty() {
            0
        } else {
            self.active_step.min(self.steps.len() - 1)
        }
    }

    /// 与 DevWinUI `StepBar / MorphingWizard` 对齐的默认样例描述符。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec!["Info".to_owned(), "Config".to_owned(), "Done".to_owned()],
            1,
        )
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射步骤条向导容器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_step_bar_wizard(
    node: u64,
    desc: &StepBarWizardDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_step_bar_wizard_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射步骤条向导容器图元，并通过外部字形塑形回调绘制步骤标题与内容区文本。
#[must_use]
pub fn emit_step_bar_wizard_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &StepBarWizardDesc,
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
    let content_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_RAISED
    };
    let text_primary = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let text_secondary = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let step_count = desc.steps.len();
    let link_count = step_count.saturating_sub(1);
    let mut primitives = Vec::with_capacity(3 + step_count + link_count);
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

    let inner_x = desc.rect.origin.x + PANEL_PADDING;
    let inner_y = desc.rect.origin.y + PANEL_PADDING;
    let inner_w = (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0);
    let layer_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    let active_idx = desc.resolved_active_step();

    // 顶部步骤节点与连接线。
    if step_count > 0 {
        let slot_w = inner_w / step_count as f32;
        let node_y = inner_y + (STEP_BAR_HEIGHT - NODE_SIZE).max(0.0) * 0.5;
        let line_y = node_y + NODE_SIZE * 0.5;

        for idx in 0..link_count {
            let x0 = inner_x + idx as f32 * slot_w + NODE_SIZE;
            let x1 = inner_x + (idx + 1) as f32 * slot_w;
            let link_color = if disabled {
                Token::CONTROL_DISABLED_BORDER
            } else if idx < active_idx {
                Token::PRIMARY
            } else {
                Token::DIVIDER
            };
            curve_stroke(
                [x0, line_y],
                [x1, line_y],
                1.5,
                link_color,
                layer_z,
                &mut primitives,
                &mut payloads,
            );
        }

        for (idx, step_label) in desc.steps.iter().enumerate() {
            let nx = inner_x + idx as f32 * slot_w;
            let (node_bg, node_border) = if disabled {
                (Token::CONTROL_DISABLED_BG, Token::CONTROL_DISABLED_BORDER)
            } else if idx < active_idx {
                (Token::SUCCESS, Token::SUCCESS)
            } else if idx == active_idx {
                (Token::PRIMARY, Token::PRIMARY)
            } else {
                (Token::CONTROL_FILL, Token::CONTROL_STROKE)
            };
            primitives.push(outlined(
                Rect::new(nx, node_y, NODE_SIZE, NODE_SIZE),
                INNER_RADIUS,
                node_bg,
                node_border,
                1.0,
                0.0,
                layer_z,
            ));

            let label_origin = Vec2::new(
                nx + NODE_SIZE + 4.0,
                inner_y + (STEP_BAR_HEIGHT - TEXT_FONT_SIZE).max(0.0) * 0.5,
            );
            let label_color = if idx == active_idx {
                text_primary
            } else {
                text_secondary
            };
            let quads = shape(step_label, label_origin, TEXT_FONT_SIZE);
            emit_glyphs(&quads, label_color, text_z, &mut primitives, &mut payloads);
        }
    }

    // 下方向导内容卡片区。
    let content_y = inner_y + STEP_BAR_HEIGHT + 6.0;
    let content_h = (desc.rect.origin.y + desc.rect.height() - PANEL_PADDING - content_y).max(0.0);
    let content_rect = Rect::new(inner_x, content_y, inner_w, content_h);
    primitives.push(outlined(
        content_rect,
        INNER_RADIUS,
        content_bg,
        panel_border,
        1.0,
        0.0,
        layer_z,
    ));

    let body_origin = Vec2::new(
        content_rect.origin.x + 8.0,
        content_rect.origin.y + (content_h - TEXT_FONT_SIZE).max(0.0) * 0.5,
    );
    let body_quads = shape(&desc.content_text, body_origin, TEXT_FONT_SIZE);
    emit_glyphs(
        &body_quads,
        text_secondary,
        text_z,
        &mut primitives,
        &mut payloads,
    );

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, PANEL_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [PANEL_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(
            A11yNode::new(
                Role::List,
                if desc.label.trim().is_empty() {
                    "Step wizard".to_owned()
                } else {
                    desc.label.clone()
                },
                desc.rect,
            )
            .clickable()
            .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::step_bar_wizard::{emit_step_bar_wizard, StepBarWizardDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_has_three_steps_and_active_middle_step() {
        let desc = StepBarWizardDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 84.0));
        assert_eq!(desc.steps, vec!["Info", "Config", "Done"]);
        assert_eq!(desc.resolved_active_step(), 1);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = StepBarWizardDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 84.0));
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
                        counts.push(emit_step_bar_wizard(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
