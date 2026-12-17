//! 非锚定浮层表面（`Popup`）。
//!
//! # 历史展台组件（已弃用）
//!
//! 本模块为早期静态展台对等卡片，停留在普通流层且未接入 `OverlayManager` 与
//! `SurfaceChrome::overlay` 材质通道，仅保留用于历史展台回归兼容。
//! 新代码请改用：
//! - 瞬态轻关闭锚定弹层：`Flyout` / `Popover`（`OverlaySurface::popover` + `SurfaceChrome::overlay`）
//! - 常驻或半常驻非阻断悬浮面：`FloatingSurface`（`OverlaySurface::floating_chrome`）

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 浮层外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const POPUP_RADIUS: f32 = 8.0;
/// 分隔线直角圆角半径（`0.0`）。
const DIVIDER_RADIUS: f32 = 0.0;
/// 浮层水平内边距（逻辑像素）。
const POPUP_PADDING_X: f32 = 12.0;
/// 浮层垂直内边距（逻辑像素）。
const POPUP_PADDING_Y: f32 = 10.0;
/// 标题区高度（逻辑像素）。
const TITLE_HEIGHT: f32 = 22.0;
/// 标题文本字号（逻辑像素）。
const TITLE_FONT_SIZE: f32 = 14.0;
/// 正文文本字号（逻辑像素）。
const BODY_FONT_SIZE: f32 = 13.0;
/// 浮层柔和阴影模糊半径（逻辑像素）。
const POPUP_SHADOW: f32 = 0.0;

/// 非锚定浮层表面描述符（历史展台组件，已弃用；新代码请使用 `Flyout` / `Popover` / `OverlaySurface`）。
#[deprecated(
    note = "Legacy showcase control; prefer Flyout, Popover, or OverlaySurface with SurfaceChrome::overlay instead."
)]
#[derive(Clone, Debug, PartialEq)]
pub struct PopupDesc {
    /// 浮层外框矩形。
    pub rect: Rect,
    /// 浮层标题文本。
    pub title: String,
    /// 浮层正文文本。
    pub body: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

#[expect(deprecated)]
impl PopupDesc {
    /// 创建非锚定浮层表面描述符（已弃用，请改用 `Flyout` / `Popover` / `OverlaySurface`）。
    #[deprecated(
        note = "Legacy showcase control; prefer Flyout, Popover, or OverlaySurface with SurfaceChrome::overlay instead."
    )]
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            rect,
            title: title.into(),
            body: body.into(),
            z: 200.0,
        }
    }

    /// 设置基础绘制顺序键（已弃用，请改用 `OverlaySurface` 统一 Z 域通道）。
    #[deprecated(
        note = "Legacy showcase control; prefer Flyout, Popover, or OverlaySurface with SurfaceChrome::overlay instead."
    )]
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（`"Popup Surface"` / `"Unanchored overlay"`，仅供历史展台兼容）。
    #[deprecated(
        note = "Legacy showcase control; prefer Flyout, Popover, or OverlaySurface with SurfaceChrome::overlay instead."
    )]
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self {
            rect,
            title: "Popup Surface".to_owned(),
            body: "Unanchored overlay".to_owned(),
            z: 200.0,
        }
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射非锚定浮层表面图元（历史展台组件，已弃用；新代码请使用 `Flyout` / `Popover` / `OverlaySurface`）。
#[deprecated(
    note = "Legacy showcase control; prefer Flyout, Popover, or OverlaySurface with SurfaceChrome::overlay instead."
)]
#[expect(deprecated)]
#[must_use]
pub fn emit_popup(node: u64, desc: &PopupDesc, state: ControlState) -> WidgetOutput {
    emit_popup_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射非锚定浮层表面图元，并通过外部字形塑形回调绘制标题与正文文本（历史展台组件，已弃用；新代码请使用 `Flyout` / `Popover` / `OverlaySurface`）。
#[deprecated(
    note = "Legacy showcase control; prefer Flyout, Popover, or OverlaySurface with SurfaceChrome::overlay instead."
)]
#[expect(deprecated)]
#[must_use]
pub fn emit_popup_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &PopupDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let surface_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else {
        Token::OVERLAY_BG
    };
    let surface_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let divider_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::DIVIDER
    };
    let title_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let body_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(3);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        POPUP_RADIUS,
        surface_bg,
        surface_border,
        1.0,
        POPUP_SHADOW,
        base_z,
    ));

    let inner_x = desc.rect.origin.x + POPUP_PADDING_X;
    let inner_w = (desc.rect.width() - POPUP_PADDING_X * 2.0).max(0.0);
    let title_y = desc.rect.origin.y + POPUP_PADDING_Y;
    let divider_y = title_y + TITLE_HEIGHT + 4.0;

    primitives.push(surface(
        Rect::new(inner_x, divider_y, inner_w, 1.0),
        DIVIDER_RADIUS,
        divider_color,
        base_z.saturating_add(1),
    ));

    let text_z = base_z.saturating_add(2);
    let title_origin = Vec2::new(
        inner_x,
        title_y + (TITLE_HEIGHT - TITLE_FONT_SIZE).max(0.0) * 0.5,
    );
    let title_quads = shape(&desc.title, title_origin, TITLE_FONT_SIZE);
    emit_glyphs(
        &title_quads,
        title_color,
        text_z,
        &mut primitives,
        &mut payloads,
    );

    let body_origin = Vec2::new(inner_x, divider_y + 8.0);
    let body_quads = shape(&desc.body, body_origin, BODY_FONT_SIZE);
    emit_glyphs(
        &body_quads,
        body_color,
        text_z,
        &mut primitives,
        &mut payloads,
    );

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, POPUP_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [POPUP_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(
            A11yNode::new(
                Role::Dialog,
                if desc.title.is_empty() {
                    "Popup".to_owned()
                } else {
                    desc.title.clone()
                },
                desc.rect,
            )
            .with_modal(true)
            .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
#[expect(deprecated)]
mod tests {
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::popup::{emit_popup, PopupDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_uses_overlay_surface_and_border() {
        let desc = PopupDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 96.0));
        assert_eq!(desc.title, "Popup Surface");
        assert_eq!(desc.body, "Unanchored overlay");
        let output = emit_popup(1, &desc, ControlState::default());
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            u32::from(Token::OVERLAY_BG.raw())
        );
        assert_eq!(
            output.primitives[0].border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = PopupDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 96.0));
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
                        counts.push(emit_popup(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
