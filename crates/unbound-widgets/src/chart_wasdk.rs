//! WASDK 实验性笛卡尔图表（`ChartWasdk`）。
//!
//! 对齐 Windows App SDK 实验性图表控件：提供直角坐标轴、柱状数据序列与叠加折线趋势，
//! 并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 柱状条圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const BAR_RADIUS: f32 = 4.0;
/// 坐标轴直角圆角半径（`0.0`）。
const AXIS_RADIUS: f32 = 0.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 10.0;
/// 图表标题高度（逻辑像素）。
const TITLE_HEIGHT: f32 = 18.0;
/// 图表标题字号（逻辑像素）。
const TITLE_FONT_SIZE: f32 = 12.0;

/// WASDK 实验性笛卡尔柱状/折线图表描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ChartWasdkDesc {
    /// 图表外框矩形。
    pub rect: Rect,
    /// 图表标题文本。
    pub title: String,
    /// 柱状与折线共享的数据点数值列表（非负值）。
    pub values: Vec<f32>,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl ChartWasdkDesc {
    /// 创建 WASDK 实验性笛卡尔图表描述符。
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>, values: Vec<f32>) -> Self {
        Self {
            rect,
            title: title.into(),
            values,
            z: 100.0,
        }
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（`"Cartesian Chart"`，4 个数据点）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Cartesian Chart", vec![0.4, 0.75, 0.55, 0.9])
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射 WASDK 实验性笛卡尔图表图元（不含文本字形塑形）。
#[must_use]
pub fn emit_chart_wasdk(node: u64, desc: &ChartWasdkDesc, state: ControlState) -> WidgetOutput {
    emit_chart_wasdk_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射 WASDK 实验性笛卡尔图表图元，并通过外部字形塑形回调绘制图表标题。
#[must_use]
pub fn emit_chart_wasdk_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ChartWasdkDesc,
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
    let axis_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::OUTLINE
    };
    let bar_color = if disabled {
        Token::SLIDER_FILL_DISABLED
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else if hovered {
        Token::PRIMARY_HOVER
    } else {
        Token::PRIMARY_SOFT
    };
    let line_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::PRIMARY
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let count = desc.values.len();
    let seg_count = count.saturating_sub(1);
    let mut primitives = Vec::with_capacity(4 + count + seg_count);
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
    let line_z = base_z.saturating_add(2);

    let title_quads = shape(&desc.title, Vec2::new(inner_x, inner_y), TITLE_FONT_SIZE);
    emit_glyphs(
        &title_quads,
        text_color,
        line_z,
        &mut primitives,
        &mut payloads,
    );

    let plot_y = inner_y + TITLE_HEIGHT + 4.0;
    let plot_h = (desc.rect.origin.y + desc.rect.height() - PANEL_PADDING - plot_y).max(0.0);
    let plot_x = inner_x + 4.0;
    let plot_w = (inner_w - 8.0).max(0.0);

    // 笛卡尔 X/Y 坐标轴。
    primitives.push(surface(
        Rect::new(plot_x, plot_y, 1.0, plot_h),
        AXIS_RADIUS,
        axis_color,
        layer_z,
    ));
    primitives.push(surface(
        Rect::new(plot_x, plot_y + plot_h, plot_w, 1.0),
        AXIS_RADIUS,
        axis_color,
        layer_z,
    ));

    let max_val = desc
        .values
        .iter()
        .copied()
        .fold(0.0_f32, |acc, v| acc.max(v.max(0.0)))
        .max(1e-3);

    if count > 0 && plot_w > 0.0 && plot_h > 0.0 {
        let slot_w = plot_w / count as f32;
        let bar_w = (slot_w * 0.56).max(4.0);
        let mut centers = Vec::with_capacity(count);

        for (idx, raw) in desc.values.iter().enumerate() {
            let norm = (raw.max(0.0) / max_val).clamp(0.0, 1.0);
            let bar_h = (plot_h * 0.85) * norm;
            let bx = plot_x + idx as f32 * slot_w + (slot_w - bar_w) * 0.5;
            let by = plot_y + plot_h - bar_h;
            primitives.push(surface(
                Rect::new(bx, by, bar_w, bar_h),
                BAR_RADIUS,
                bar_color,
                layer_z,
            ));
            centers.push([bx + bar_w * 0.5, by]);
        }

        for pair in centers.windows(2) {
            curve_stroke(
                pair[0],
                pair[1],
                1.75,
                line_color,
                line_z,
                &mut primitives,
                &mut payloads,
            );
        }
    }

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
        a11y: Some(A11yNode::new(Role::Figure, if desc.title.trim().is_empty() { "Chart".to_owned() } else { desc.title.clone() }, desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::chart_wasdk::{emit_chart_wasdk, ChartWasdkDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_four_data_points() {
        let desc = ChartWasdkDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 140.0));
        assert_eq!(desc.title, "Cartesian Chart");
        assert_eq!(desc.values.len(), 4);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = ChartWasdkDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 140.0));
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
                        counts.push(emit_chart_wasdk(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
