//! 带坐标网格的虚拟化画布视图（`CanvasView`）。
//!
//! 对齐 Windows Community Toolkit `CanvasLayout` / 虚拟化画布视图：
//! 在带坐标网格的画布表面上按绝对坐标定位多个节点，保持 24 态恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 画布外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 画布定位节点圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const NODE_RADIUS: f32 = 4.0;
/// 网格线圆角半径。
const GRID_LINE_RADIUS: f32 = 0.0;
/// 坐标网格线宽（逻辑像素）。
const GRID_LINE_THICKNESS: f32 = 1.0;
/// 节点标签字号（逻辑像素）。
const NODE_FONT_SIZE: f32 = 12.0;
/// 节点定位图钉点直径（逻辑像素）。
const PIN_DOT_SIZE: f32 = 6.0;

/// 画布视图中的定位节点描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasViewItem {
    /// 相对画布左上角的 X 坐标（逻辑像素）。
    pub x: f32,
    /// 相对画布左上角的 Y 坐标（逻辑像素）。
    pub y: f32,
    /// 节点宽度（逻辑像素）。
    pub width: f32,
    /// 节点高度（逻辑像素）。
    pub height: f32,
    /// 节点展示标签。
    pub label: String,
}

impl CanvasViewItem {
    /// 创建画布定位节点。
    #[must_use]
    pub fn new(x: f32, y: f32, width: f32, height: f32, label: impl Into<String>) -> Self {
        Self {
            x,
            y,
            width: width.max(0.0),
            height: height.max(0.0),
            label: label.into(),
        }
    }
}

/// 虚拟化画布视图描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasViewDesc {
    /// 画布外框矩形。
    pub rect: Rect,
    /// 坐标网格步长（逻辑像素）。
    pub grid_step: f32,
    /// 画布内的定位节点列表。
    pub items: Vec<CanvasViewItem>,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl CanvasViewDesc {
    /// 创建虚拟化画布视图描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            grid_step: 24.0,
            items: Vec::new(),
            z: 100.0,
        }
    }

    /// 设置坐标网格步长（最小钳制为 `8.0`）。
    #[must_use]
    pub fn with_grid_step(mut self, grid_step: f32) -> Self {
        self.grid_step = grid_step.max(8.0);
        self
    }

    /// 设置画布定位节点列表。
    #[must_use]
    pub fn with_items(mut self, items: Vec<CanvasViewItem>) -> Self {
        self.items = items;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（适配 `220x96`，含 `"Pin 1"` 与 `"Pin 2"`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect).with_grid_step(24.0).with_items(vec![
            CanvasViewItem::new(16.0, 14.0, 76.0, 28.0, "Pin 1"),
            CanvasViewItem::new(118.0, 48.0, 76.0, 28.0, "Pin 2"),
        ])
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射虚拟化画布视图图元（不含文本字形塑形）。
#[must_use]
pub fn emit_canvas_view(node: u64, desc: &CanvasViewDesc, state: ControlState) -> WidgetOutput {
    emit_canvas_view_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射虚拟化画布视图图元，并通过外部字形塑形回调绘制节点标签。
#[must_use]
pub fn emit_canvas_view_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &CanvasViewDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let canvas_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CANVAS_BACKDROP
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
    let grid_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::GRID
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
        Token::CANVAS_NODE
    };
    let node_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::CANVAS_NODE_SELECTED
    } else {
        Token::CONTROL_STROKE
    };
    let pin_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::PRIMARY
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let step = desc.grid_step.max(8.0);
    let v_lines = (desc.rect.width() / step).floor().max(0.0) as usize;
    let h_lines = (desc.rect.height() / step).floor().max(0.0) as usize;

    let mut primitives = Vec::with_capacity(2 + v_lines + h_lines + desc.items.len() * 2);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        PANEL_RADIUS,
        canvas_bg,
        panel_border,
        1.0,
        0.0,
        base_z,
    ));

    let grid_z = base_z.saturating_add(1);
    for col in 1..v_lines {
        let x = desc.rect.origin.x + col as f32 * step;
        let line_rect = Rect::new(
            x,
            desc.rect.origin.y + 1.0,
            GRID_LINE_THICKNESS,
            (desc.rect.height() - 2.0).max(0.0),
        );
        primitives.push(surface(line_rect, GRID_LINE_RADIUS, grid_color, grid_z));
    }
    for row in 1..h_lines {
        let y = desc.rect.origin.y + row as f32 * step;
        let line_rect = Rect::new(
            desc.rect.origin.x + 1.0,
            y,
            (desc.rect.width() - 2.0).max(0.0),
            GRID_LINE_THICKNESS,
        );
        primitives.push(surface(line_rect, GRID_LINE_RADIUS, grid_color, grid_z));
    }

    let node_z = base_z.saturating_add(2);
    let text_z = base_z.saturating_add(3);
    for item in &desc.items {
        let item_rect = Rect::new(
            desc.rect.origin.x + item.x,
            desc.rect.origin.y + item.y,
            item.width,
            item.height,
        );
        primitives.push(outlined(
            item_rect,
            NODE_RADIUS,
            node_bg,
            node_border,
            1.0,
            0.0,
            node_z,
        ));
        let pin_rect = Rect::new(
            item_rect.origin.x + 6.0,
            item_rect.origin.y + (item_rect.height() - PIN_DOT_SIZE) * 0.5,
            PIN_DOT_SIZE,
            PIN_DOT_SIZE,
        );
        primitives.push(surface(pin_rect, PIN_DOT_SIZE * 0.5, pin_color, text_z));

        let origin = Vec2::new(
            item_rect.origin.x + 16.0,
            item_rect.origin.y + (item_rect.height() - NODE_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&item.label, origin, NODE_FONT_SIZE);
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
        a11y: Some(A11yNode::new(Role::Group, "CanvasView", desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::canvas_view::{emit_canvas_view, CanvasViewDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_places_two_pinned_nodes() {
        let desc = CanvasViewDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 96.0));
        assert_eq!(desc.items.len(), 2);
        assert_eq!(desc.items[0].label, "Pin 1");
        assert_eq!(desc.items[1].label, "Pin 2");
        let output = emit_canvas_view(1, &desc, ControlState::default());
        assert!(output.primitives.len() > 6);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = CanvasViewDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 96.0));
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
                        counts.push(emit_canvas_view(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
