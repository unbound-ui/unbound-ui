//! 数字墨迹画布（`InkCanvas`）。
//!
//! 对齐 WinUI 3 `InkCanvas`：由顶部简化墨迹工具栏（笔、荧光笔、橡皮擦槽位）与下方画布区组成，
//! 内置 2 条确定性笔迹折线，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, focus_ring, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 工具栏按钮与画布圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const INNER_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 8.0;
/// 顶部工具栏高度（逻辑像素）。
const TOOLBAR_HEIGHT: f32 = 24.0;
/// 工具栏标题字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 12.0;

/// 数字墨迹画布描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct InkCanvasDesc {
    /// 墨迹画布外框矩形。
    pub rect: Rect,
    /// 工具栏状态标签。
    pub tool_label: String,
    /// 当前选中工具索引（`0..=2`）。
    pub active_tool: usize,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl InkCanvasDesc {
    /// 创建数字墨迹画布描述符。
    #[must_use]
    pub fn new(rect: Rect, tool_label: impl Into<String>) -> Self {
        Self {
            rect,
            tool_label: tool_label.into(),
            active_tool: 0,
            z: 100.0,
        }
    }

    /// 设置当前激活的工具索引。
    #[must_use]
    pub fn with_active_tool(mut self, active_tool: usize) -> Self {
        self.active_tool = active_tool.min(2);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（`"Ink Pen"`，默认激活第 0 个工具）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Ink Pen").with_active_tool(0)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射数字墨迹画布图元（不含文本字形塑形）。
#[must_use]
pub fn emit_ink_canvas(node: u64, desc: &InkCanvasDesc, state: ControlState) -> WidgetOutput {
    emit_ink_canvas_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射数字墨迹画布图元，并通过外部字形塑形回调绘制工具栏标签。
#[must_use]
pub fn emit_ink_canvas_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &InkCanvasDesc,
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
    let canvas_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_RAISED
    };
    let ink_primary = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::PRIMARY
    };
    let ink_secondary = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::ACCENT
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(11);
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
    let stroke_z = base_z.saturating_add(2);

    // 顶部工具栏 3 个工具槽位。
    let active = desc.active_tool.min(2);
    for idx in 0..3 {
        let is_active = idx == active;
        let slot_bg = if disabled {
            Token::CONTROL_DISABLED_BG
        } else if is_active {
            Token::PRIMARY_SOFT
        } else {
            Token::CONTROL_FILL
        };
        let slot_border = if disabled {
            Token::CONTROL_DISABLED_BORDER
        } else if is_active {
            Token::PRIMARY
        } else {
            Token::CONTROL_STROKE
        };
        let slot_rect = Rect::new(
            inner_x + idx as f32 * 26.0,
            inner_y,
            22.0,
            TOOLBAR_HEIGHT,
        );
        primitives.push(outlined(
            slot_rect,
            INNER_RADIUS,
            slot_bg,
            slot_border,
            1.0,
            0.0,
            layer_z,
        ));
    }

    let label_origin = Vec2::new(
        inner_x + 84.0,
        inner_y + (TOOLBAR_HEIGHT - LABEL_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.tool_label, label_origin, LABEL_FONT_SIZE);
    emit_glyphs(&quads, text_color, stroke_z, &mut primitives, &mut payloads);

    // 下方墨迹绘制区与 2 条确定性笔迹折线（每条 2 段）。
    let canvas_y = inner_y + TOOLBAR_HEIGHT + 6.0;
    let canvas_h = (desc.rect.origin.y + desc.rect.height() - PANEL_PADDING - canvas_y).max(0.0);
    let canvas_rect = Rect::new(inner_x, canvas_y, inner_w, canvas_h);
    primitives.push(surface(canvas_rect, INNER_RADIUS, canvas_bg, layer_z));

    let x0 = canvas_rect.origin.x + canvas_rect.width() * 0.12;
    let x1 = canvas_rect.origin.x + canvas_rect.width() * 0.45;
    let x2 = canvas_rect.origin.x + canvas_rect.width() * 0.84;
    let y_top = canvas_rect.origin.y + canvas_rect.height() * 0.30;
    let y_mid = canvas_rect.origin.y + canvas_rect.height() * 0.56;
    let y_bot = canvas_rect.origin.y + canvas_rect.height() * 0.78;

    // 确定性笔迹折线 1。
    curve_stroke(
        [x0, y_mid],
        [x1, y_top],
        2.0,
        ink_primary,
        stroke_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [x1, y_top],
        [x2, y_mid],
        2.0,
        ink_primary,
        stroke_z,
        &mut primitives,
        &mut payloads,
    );

    // 确定性笔迹折线 2。
    curve_stroke(
        [x0 + 8.0, y_bot],
        [x1 + 6.0, y_mid],
        2.0,
        ink_secondary,
        stroke_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [x1 + 6.0, y_mid],
        [x2 - 6.0, y_bot - 4.0],
        2.0,
        ink_secondary,
        stroke_z,
        &mut primitives,
        &mut payloads,
    );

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
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [PANEL_RADIUS; 4],
                })
                .with_cursor(CursorKind::Crosshair)
        }),
        a11y: Some(
            A11yNode::new(Role::Canvas, desc.tool_label.clone(), desc.rect).disabled(disabled),
        ),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::ink_canvas::{emit_ink_canvas, InkCanvasDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_emits_two_ink_polylines() {
        let desc = InkCanvasDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 148.0));
        assert_eq!(desc.tool_label, "Ink Pen");
        let output = emit_ink_canvas(1, &desc, ControlState::default());
        assert_eq!(output.payloads.len(), 4);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = InkCanvasDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 148.0));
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
                        counts.push(emit_ink_canvas(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
