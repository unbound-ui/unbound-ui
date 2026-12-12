//! 视差滚动容器（`ParallaxView`）。
//!
//! 对齐 WinUI 3 `ParallaxView`：以固定偏移快照形式呈现背景装饰层与前景内容层的视差层级，
//! 并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 背景色块与前景卡片圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const LAYER_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 10.0;
/// 前景标题字号（逻辑像素）。
const TITLE_FONT_SIZE: f32 = 14.0;

/// 视差滚动容器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ParallaxViewDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 前景内容标题。
    pub title: String,
    /// 背景层水平视差偏移量（逻辑像素）。
    pub shift_x: f32,
    /// 背景层垂直视差偏移量（逻辑像素）。
    pub shift_y: f32,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl ParallaxViewDesc {
    /// 创建视差滚动容器描述符。
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>) -> Self {
        Self {
            rect,
            title: title.into(),
            shift_x: 12.0,
            shift_y: 8.0,
            z: 100.0,
        }
    }

    /// 设置背景层固定视差偏移快照。
    #[must_use]
    pub fn with_shift(mut self, shift_x: f32, shift_y: f32) -> Self {
        self.shift_x = shift_x;
        self.shift_y = shift_y;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（`"Parallax Foreground"`，固定偏移 `12.0 / 8.0`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Parallax Foreground").with_shift(12.0, 8.0)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射视差滚动容器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_parallax_view(
    node: u64,
    desc: &ParallaxViewDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_parallax_view_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射视差滚动容器图元，并通过外部字形塑形回调绘制前景标题文本。
#[must_use]
pub fn emit_parallax_view_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ParallaxViewDesc,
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
        Token::SURFACE_SUNKEN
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
    let back_tile_primary = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::PRIMARY_SOFT
    };
    let back_tile_secondary = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::SECONDARY_SOFT
    };
    let fore_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CARD_BG
    };
    let fore_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::CARD_BORDER
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(5);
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

    let bg_z = base_z.saturating_add(1);
    let fg_z = base_z.saturating_add(2);
    let text_z = base_z.saturating_add(3);

    let sx = desc.shift_x.clamp(-24.0, 24.0);
    let sy = desc.shift_y.clamp(-24.0, 24.0);
    let tile_w = (desc.rect.width() * 0.42).max(24.0);
    let tile_h = (desc.rect.height() * 0.36).max(20.0);

    // 远景视差装饰层（按固定偏移快照排版）。
    let back_a = Rect::new(
        desc.rect.origin.x + PANEL_PADDING + sx.max(0.0),
        desc.rect.origin.y + PANEL_PADDING + sy.max(0.0),
        tile_w,
        tile_h,
    );
    let back_b = Rect::new(
        (desc.rect.origin.x + desc.rect.width() - PANEL_PADDING - tile_w + sx * 0.5)
            .max(desc.rect.origin.x + PANEL_PADDING),
        (desc.rect.origin.y + desc.rect.height() - PANEL_PADDING - tile_h - sy.max(0.0) * 0.5)
            .max(desc.rect.origin.y + PANEL_PADDING),
        tile_w,
        tile_h,
    );
    primitives.push(surface(back_a, LAYER_RADIUS, back_tile_primary, bg_z));
    primitives.push(surface(back_b, LAYER_RADIUS, back_tile_secondary, bg_z));

    // 前景内容卡片层。
    let fg_margin_x = 18.0;
    let fg_margin_y = 22.0;
    let fg_rect = Rect::new(
        desc.rect.origin.x + fg_margin_x,
        desc.rect.origin.y + fg_margin_y,
        (desc.rect.width() - fg_margin_x * 2.0).max(0.0),
        (desc.rect.height() - fg_margin_y * 2.0).max(0.0),
    );
    primitives.push(outlined(
        fg_rect,
        LAYER_RADIUS,
        fore_bg,
        fore_border,
        1.0,
        0.0,
        fg_z,
    ));

    let title_origin = Vec2::new(
        fg_rect.origin.x + 10.0,
        fg_rect.origin.y + (fg_rect.height() - TITLE_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.title, title_origin, TITLE_FONT_SIZE);
    emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);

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
        a11y: Some(A11yNode::new(Role::Group, desc.title.clone(), desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::parallax_view::{emit_parallax_view, ParallaxViewDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_title_and_shift() {
        let desc = ParallaxViewDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 120.0));
        assert_eq!(desc.title, "Parallax Foreground");
        assert_eq!(desc.shift_x, 12.0);
        assert_eq!(desc.shift_y, 8.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = ParallaxViewDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 120.0));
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
                        counts.push(emit_parallax_view(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
