//! 图形交换链合成表面（`SwapChainPanel`）。
//!
//! 对齐 WinUI 3 `SwapChainPanel`（归类为 `HostOrHardwareDependent`）：
//! 提供 DirectX/Vulkan 交换链宿主画布占位、对角线栅格参考与后端标签，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, focus_ring, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 内部交换链画布圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const SURFACE_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 8.0;
/// 后端标识标签字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 12.0;

/// 图形交换链合成表面描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SwapChainPanelDesc {
    /// 合成面板外框矩形。
    pub rect: Rect,
    /// 图形后端或交换链描述标签。
    pub backend_label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl SwapChainPanelDesc {
    /// 创建图形交换链合成表面描述符。
    #[must_use]
    pub fn new(rect: Rect, backend_label: impl Into<String>) -> Self {
        Self {
            rect,
            backend_label: backend_label.into(),
            z: 100.0,
        }
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（`"SwapChain Surface"`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "SwapChain Surface")
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射图形交换链合成表面图元（不含文本字形塑形）。
#[must_use]
pub fn emit_swap_chain_panel(
    node: u64,
    desc: &SwapChainPanelDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_swap_chain_panel_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射图形交换链合成表面图元，并通过外部字形塑形回调绘制后端标签。
#[must_use]
pub fn emit_swap_chain_panel_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &SwapChainPanelDesc,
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
        Token::CANVAS_BACKDROP
    };
    let guide_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::GRID
    };
    let badge_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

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

    let surf_rect = Rect::new(
        desc.rect.origin.x + PANEL_PADDING,
        desc.rect.origin.y + PANEL_PADDING,
        (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0),
        (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0),
    );
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    primitives.push(surface(surf_rect, SURFACE_RADIUS, canvas_bg, layer_z));

    // 交换链视口对角线边界示意线。
    let x0 = surf_rect.origin.x + 8.0;
    let y0 = surf_rect.origin.y + 8.0;
    let x1 = (surf_rect.origin.x + surf_rect.width() - 8.0).max(x0);
    let y1 = (surf_rect.origin.y + surf_rect.height() - 8.0).max(y0);
    curve_stroke(
        [x0, y0],
        [x1, y1],
        1.0,
        guide_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [x1, y0],
        [x0, y1],
        1.0,
        guide_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let badge_w = (surf_rect.width() * 0.6).clamp(0.0, 156.0);
    let badge_h = 22.0_f32.min(surf_rect.height());
    let badge_rect = Rect::new(
        surf_rect.origin.x + (surf_rect.width() - badge_w) * 0.5,
        surf_rect.origin.y + (surf_rect.height() - badge_h) * 0.5,
        badge_w,
        badge_h,
    );
    primitives.push(outlined(
        badge_rect,
        SURFACE_RADIUS,
        badge_bg,
        panel_border,
        1.0,
        0.0,
        glyph_z,
    ));

    let label_origin = Vec2::new(
        badge_rect.origin.x + 8.0,
        badge_rect.origin.y + (badge_h - LABEL_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.backend_label, label_origin, LABEL_FONT_SIZE);
    emit_glyphs(
        &quads,
        text_color,
        base_z.saturating_add(3),
        &mut primitives,
        &mut payloads,
    );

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
        a11y: Some(
            A11yNode::new(Role::Group, desc.backend_label.clone(), desc.rect).disabled(disabled),
        ),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::swap_chain_panel::{emit_swap_chain_panel, SwapChainPanelDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_backend_label() {
        let desc = SwapChainPanelDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 140.0));
        assert_eq!(desc.backend_label, "SwapChain Surface");
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = SwapChainPanelDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 140.0));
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
                        counts.push(emit_swap_chain_panel(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
