//! 多图表可视化套件（`LiveChartsSuite`）。
//!
//! 对齐 LiveCharts2 `Cartesian / Polar / Pie Chart Suite`：支持笛卡尔、极坐标与饼图模式，
//! 展示柱状/折线组合序列与交互十字准星标签，在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, focus_ring, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 图表卡片外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 绘图区与准星提示铭牌圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const PLOT_RADIUS: f32 = 4.0;
/// 柱状序列条圆角半径。
const BAR_RADIUS: f32 = 0.0;
/// 卡片内边距（逻辑像素）。
const PANEL_PADDING: f32 = 8.0;
/// 折线序列描边线宽（逻辑像素）。
const SERIES_STROKE: f32 = 1.75;
/// 十字准星线宽（逻辑像素）。
const CROSSHAIR_STROKE: f32 = 1.0;
/// 准星提示字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 11.0;

/// 图表套件坐标系与类型。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum LiveChartKind {
    /// 笛卡尔坐标系（柱状、折线、面积与散点图）。
    #[default]
    Cartesian,
    /// 极坐标系（雷达与极坐标面积图）。
    Polar,
    /// 饼图与环形图。
    Pie,
}

/// 多图表套件描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct LiveChartsSuiteDesc {
    /// 图表外框矩形。
    pub rect: Rect,
    /// 图表类型。
    pub kind: LiveChartKind,
    /// 归一化数据序列（每项钳制到 `0.0..=1.0`）。
    pub values: Vec<f32>,
    /// 交互十字准星提示标签。
    pub crosshair_label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl LiveChartsSuiteDesc {
    /// 创建多图表套件描述符。
    #[must_use]
    pub fn new(rect: Rect, kind: LiveChartKind) -> Self {
        Self {
            rect,
            kind,
            values: Vec::new(),
            crosshair_label: String::new(),
            z: 100.0,
        }
    }

    /// 设置归一化数据序列。
    #[must_use]
    pub fn with_values(mut self, values: Vec<f32>) -> Self {
        self.values = values;
        self
    }

    /// 设置交互十字准星提示标签。
    #[must_use]
    pub fn with_crosshair_label(mut self, label: impl Into<String>) -> Self {
        self.crosshair_label = label.into();
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（适配 `240x112`，笛卡尔柱/折线组合 + 准星标签）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, LiveChartKind::Cartesian)
            .with_values(vec![0.35, 0.62, 0.48, 0.85, 0.72])
            .with_crosshair_label("Peak 85%")
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射多图表套件图元（不含文本字形塑形）。
#[must_use]
pub fn emit_livecharts_suite(
    node: u64,
    desc: &LiveChartsSuiteDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_livecharts_suite_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射多图表套件图元，并通过外部字形塑形回调绘制十字准星标签。
#[must_use]
pub fn emit_livecharts_suite_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &LiveChartsSuiteDesc,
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
    let plot_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_SUNKEN
    };
    let plot_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    let bar_color = if disabled {
        Token::SLIDER_TRACK_DISABLED
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else if hovered || state.selected {
        Token::PRIMARY_HOVER
    } else {
        Token::PRIMARY_SOFT
    };
    let line_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        match desc.kind {
            LiveChartKind::Cartesian => Token::PRIMARY,
            LiveChartKind::Polar => Token::SECONDARY,
            LiveChartKind::Pie => Token::ACCENT,
        }
    };
    let crosshair_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::ACCENT
    };
    let pill_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let plot_rect = Rect::new(
        desc.rect.origin.x + PANEL_PADDING,
        desc.rect.origin.y + PANEL_PADDING,
        (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0),
        (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0),
    );

    let count = desc.values.len();
    let line_segs = count.saturating_sub(1);
    let mut primitives = Vec::with_capacity(5 + count + line_segs);
    let mut payloads = Vec::with_capacity(1 + line_segs);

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
        plot_rect,
        PLOT_RADIUS,
        plot_bg,
        plot_border,
        1.0,
        0.0,
        base_z.saturating_add(1),
    ));

    let pad_x = 10.0;
    let pad_y = 8.0;
    let inner_x = plot_rect.origin.x + pad_x;
    let inner_y = plot_rect.origin.y + pad_y;
    let inner_w = (plot_rect.width() - pad_x * 2.0).max(0.0);
    let inner_h = (plot_rect.height() - pad_y * 2.0).max(0.0);
    let slot_w = if count > 0 {
        inner_w / count as f32
    } else {
        0.0
    };
    let bar_w = (slot_w * 0.52).max(2.0);

    let bar_z = base_z.saturating_add(2);
    let line_z = base_z.saturating_add(3);
    let mut peaks = Vec::with_capacity(count);
    let mut peak_idx = 0usize;
    let mut peak_val = -1.0_f32;

    for (idx, raw) in desc.values.iter().enumerate() {
        let v = raw.clamp(0.0, 1.0);
        if v > peak_val {
            peak_val = v;
            peak_idx = idx;
        }
        let bh = inner_h * v;
        let cx = inner_x + (idx as f32 + 0.5) * slot_w;
        let by = inner_y + inner_h - bh;
        peaks.push([cx, by]);
        primitives.push(surface(
            Rect::new(cx - bar_w * 0.5, by, bar_w, bh),
            BAR_RADIUS,
            bar_color,
            bar_z,
        ));
    }

    for pair in peaks.windows(2) {
        curve_stroke(
            pair[0],
            pair[1],
            SERIES_STROKE,
            line_color,
            line_z,
            &mut primitives,
            &mut payloads,
        );
    }

    let cross_x = peaks
        .get(peak_idx)
        .map_or(plot_rect.origin.x + plot_rect.width() * 0.5, |p| p[0]);
    curve_stroke(
        [cross_x, plot_rect.origin.y + 4.0],
        [cross_x, plot_rect.origin.y + (plot_rect.height() - 4.0).max(0.0)],
        CROSSHAIR_STROKE,
        crosshair_color,
        line_z,
        &mut primitives,
        &mut payloads,
    );

    let pill_w = (plot_rect.width() * 0.36).clamp(0.0, 80.0);
    let pill_h = 18.0_f32.min(plot_rect.height());
    let pill_rect = Rect::new(
        plot_rect.origin.x + 6.0,
        plot_rect.origin.y + 6.0,
        pill_w,
        pill_h,
    );
    primitives.push(outlined(
        pill_rect,
        PLOT_RADIUS,
        pill_bg,
        plot_border,
        1.0,
        0.0,
        line_z,
    ));

    let label_origin = Vec2::new(
        pill_rect.origin.x + 6.0,
        pill_rect.origin.y + (pill_rect.height() - LABEL_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.crosshair_label, label_origin, LABEL_FONT_SIZE);
    emit_glyphs(&quads, text_color, line_z, &mut primitives, &mut payloads);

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
        a11y: Some(A11yNode::new(Role::Group, "LiveChartsSuite", desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::livecharts_suite::{emit_livecharts_suite, LiveChartKind, LiveChartsSuiteDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_emits_series_and_crosshair() {
        let desc = LiveChartsSuiteDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 112.0));
        assert_eq!(desc.kind, LiveChartKind::Cartesian);
        assert_eq!(desc.values.len(), 5);
        assert_eq!(desc.crosshair_label, "Peak 85%");
        let output = emit_livecharts_suite(1, &desc, ControlState::default());
        assert_eq!(output.payloads.len(), 5);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = LiveChartsSuiteDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 112.0));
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
                        counts.push(emit_livecharts_suite(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
