//! 低延迟墨迹输入与笔迹层（`InkPresenter`）。
//!
//! 对齐 WinUI 3 `InkPresenter`：无工具栏装饰的纯低延迟墨迹输入层，
//! 绘制确定性笔迹折线与当前落笔点指示器，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, focus_ring, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 输入层外框与落笔点圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const LAYER_RADIUS: f32 = 4.0;
/// 笔迹线宽（逻辑像素）。
const DEFAULT_STROKE_WIDTH: f32 = 2.0;

/// 低延迟墨迹输入层描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct InkPresenterDesc {
    /// 墨迹输入层矩形。
    pub rect: Rect,
    /// 笔迹描边粗细（逻辑像素）。
    pub stroke_width: f32,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl InkPresenterDesc {
    /// 创建低延迟墨迹输入层描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            stroke_width: DEFAULT_STROKE_WIDTH,
            z: 100.0,
        }
    }

    /// 设置笔迹描边粗细。
    #[must_use]
    pub fn with_stroke_width(mut self, stroke_width: f32) -> Self {
        self.stroke_width = stroke_width.clamp(1.0, 8.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（默认 2.0px 笔迹宽度）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect).with_stroke_width(DEFAULT_STROKE_WIDTH)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射低延迟墨迹输入层图元（背景表面 + 确定性笔迹段 + 落笔点 + 焦点环）。
#[must_use]
pub fn emit_ink_presenter(
    node: u64,
    desc: &InkPresenterDesc,
    state: ControlState,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_RAISED
    };
    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let stroke_color = if disabled {
        Token::TEXT_DISABLED
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else if hovered {
        Token::PRIMARY_HOVER
    } else {
        Token::PRIMARY
    };
    let tip_color = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else {
        Token::ACCENT
    };

    let mut primitives = Vec::with_capacity(6);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        LAYER_RADIUS,
        bg,
        border,
        1.0,
        0.0,
        base_z,
    ));

    let stroke_z = base_z.saturating_add(1);
    let tip_z = base_z.saturating_add(2);
    let thickness = desc.stroke_width.clamp(1.0, 8.0);

    let p0 = [
        desc.rect.origin.x + desc.rect.width() * 0.14,
        desc.rect.origin.y + desc.rect.height() * 0.68,
    ];
    let p1 = [
        desc.rect.origin.x + desc.rect.width() * 0.38,
        desc.rect.origin.y + desc.rect.height() * 0.28,
    ];
    let p2 = [
        desc.rect.origin.x + desc.rect.width() * 0.64,
        desc.rect.origin.y + desc.rect.height() * 0.66,
    ];
    let p3 = [
        desc.rect.origin.x + desc.rect.width() * 0.86,
        desc.rect.origin.y + desc.rect.height() * 0.34,
    ];

    curve_stroke(
        p0,
        p1,
        thickness,
        stroke_color,
        stroke_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        p1,
        p2,
        thickness,
        stroke_color,
        stroke_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        p2,
        p3,
        thickness,
        stroke_color,
        stroke_z,
        &mut primitives,
        &mut payloads,
    );

    // 当前落笔点指示器。
    primitives.push(surface(
        Rect::new(p3[0] - 3.0, p3[1] - 3.0, 6.0, 6.0),
        LAYER_RADIUS,
        tip_color,
        tip_z,
    ));

    primitives.push(focus_ring(
        desc.rect,
        LAYER_RADIUS,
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
                    radii: [LAYER_RADIUS; 4],
                })
                .with_cursor(CursorKind::Crosshair)
        }),
        a11y: Some(A11yNode::new(Role::Canvas, "InkPresenter", desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::ink_presenter::{emit_ink_presenter, InkPresenterDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_emits_three_ink_segments() {
        let desc = InkPresenterDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 100.0));
        let output = emit_ink_presenter(1, &desc, ControlState::default());
        assert_eq!(output.primitives.len(), 6);
        assert_eq!(output.payloads.len(), 3);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = InkPresenterDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 100.0));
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
                        counts.push(emit_ink_presenter(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
