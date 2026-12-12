//! 绝对坐标画布面板（`CanvasPanel`）。
//!
//! 对齐 WinUI 3 `Canvas` 面板：子元素通过相对面板左上角的 `(left, top, width, height)`
//! 坐标进行绝对定位，不自动重排彼此位置。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 面板外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 子块圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const CHILD_RADIUS: f32 = 4.0;
/// 子块标签字号。
const CHILD_FONT_SIZE: f32 = 12.0;

/// 画布面板中的绝对定位子元素描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasChild {
    /// 相对面板左边缘的水平偏移（逻辑像素）。
    pub left: f32,
    /// 相对面板顶边缘的垂直偏移（逻辑像素）。
    pub top: f32,
    /// 子元素宽度（逻辑像素）。
    pub width: f32,
    /// 子元素高度（逻辑像素）。
    pub height: f32,
    /// 子元素展示标签。
    pub label: String,
}

impl CanvasChild {
    /// 创建绝对定位子元素。
    #[must_use]
    pub fn new(
        left: f32,
        top: f32,
        width: f32,
        height: f32,
        label: impl Into<String>,
    ) -> Self {
        Self {
            left,
            top,
            width: width.max(0.0),
            height: height.max(0.0),
            label: label.into(),
        }
    }

    /// 计算该子元素在全局坐标系下的矩形。
    #[must_use]
    pub fn rect_in(&self, container: Rect) -> Rect {
        Rect::new(
            container.origin.x + self.left,
            container.origin.y + self.top,
            self.width.max(0.0),
            self.height.max(0.0),
        )
    }
}

/// 绝对坐标画布面板描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasPanelDesc {
    /// 画布外框矩形。
    pub rect: Rect,
    /// 绝对定位的子元素列表。
    pub children: Vec<CanvasChild>,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl CanvasPanelDesc {
    /// 创建空的画布面板描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            children: Vec::new(),
            z: 100.0,
        }
    }

    /// 替换全部子元素列表。
    #[must_use]
    pub fn with_children(mut self, children: Vec<CanvasChild>) -> Self {
        self.children = children;
        self
    }

    /// 追加单个绝对定位子元素。
    #[must_use]
    pub fn add_child(mut self, child: CanvasChild) -> Self {
        self.children.push(child);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（3 个阶梯分布的绝对定位子块）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect).with_children(vec![
            CanvasChild::new(8.0, 8.0, 68.0, 28.0, "TopLeft"),
            CanvasChild::new(80.0, 30.0, 68.0, 28.0, "Center"),
            CanvasChild::new(144.0, 52.0, 68.0, 28.0, "Bottom"),
        ])
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射绝对坐标画布面板图元（不含文本字形塑形）。
#[must_use]
pub fn emit_canvas_panel(node: u64, desc: &CanvasPanelDesc, state: ControlState) -> WidgetOutput {
    emit_canvas_panel_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射绝对坐标画布面板图元，并通过外部字形塑形回调绘制子块标签。
#[must_use]
pub fn emit_canvas_panel_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &CanvasPanelDesc,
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

    let child_bg = if disabled {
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
    let child_border = if disabled {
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

    let mut primitives = Vec::with_capacity(2 + desc.children.len());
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

    let child_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for child in &desc.children {
        let rect = child.rect_in(desc.rect);
        primitives.push(outlined(
            rect,
            CHILD_RADIUS,
            child_bg,
            child_border,
            1.0,
            0.0,
            child_z,
        ));
        let origin = Vec2::new(
            rect.origin.x + 6.0,
            rect.origin.y + (rect.height() - CHILD_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&child.label, origin, CHILD_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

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
        a11y: Some(A11yNode::new(Role::Group, "CanvasPanel", desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::canvas_panel::{emit_canvas_panel, CanvasPanelDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn children_offset_from_canvas_origin() {
        let desc = CanvasPanelDesc::default_parity(Rect::new(10.0, 20.0, 240.0, 100.0));
        assert_eq!(desc.children.len(), 3);
        let first = desc.children[0].rect_in(desc.rect);
        assert_eq!(first.origin.x, 18.0);
        assert_eq!(first.origin.y, 28.0);
        assert_eq!(first.width(), 68.0);
        assert_eq!(first.height(), 28.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = CanvasPanelDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 100.0));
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
                        counts.push(emit_canvas_panel(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
