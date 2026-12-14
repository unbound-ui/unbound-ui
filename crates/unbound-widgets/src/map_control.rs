//! 地图瓦片视口控件（`MapControl`）。
//!
//! 对齐 WinUI 3 `MapControl`（归类为 `HostOrHardwareDependent`）：
//! 提供地图瓦片网格视口、路网矢量示意、中心定位标记点与地名标签，并在 24 态下维持恒定图元数。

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
/// 内部视口与标记圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const INNER_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 6.0;
/// 地点标签字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 12.0;

/// 地图瓦片视口描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct MapControlDesc {
    /// 地图容器外框矩形。
    pub rect: Rect,
    /// 当前中心标记点名称。
    pub location_label: String,
    /// 标记点归一化水平位置（`0.0..=1.0`）。
    pub pin_x: f32,
    /// 标记点归一化垂直位置（`0.0..=1.0`）。
    pub pin_y: f32,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl MapControlDesc {
    /// 创建地图瓦片视口描述符。
    #[must_use]
    pub fn new(rect: Rect, location_label: impl Into<String>) -> Self {
        Self {
            rect,
            location_label: location_label.into(),
            pin_x: 0.5,
            pin_y: 0.5,
            z: 100.0,
        }
    }

    /// 设置标记点归一化坐标（自动钳制到 `0.0..=1.0`）。
    #[must_use]
    pub fn with_pin(mut self, pin_x: f32, pin_y: f32) -> Self {
        self.pin_x = pin_x.clamp(0.0, 1.0);
        self.pin_y = pin_y.clamp(0.0, 1.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（`"Map Viewport"`，中心标记点）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Map Viewport").with_pin(0.5, 0.5)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射地图瓦片视口图元（不含文本字形塑形）。
#[must_use]
pub fn emit_map_control(node: u64, desc: &MapControlDesc, state: ControlState) -> WidgetOutput {
    emit_map_control_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射地图瓦片视口图元，并通过外部字形塑形回调绘制地点标签。
#[must_use]
pub fn emit_map_control_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &MapControlDesc,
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
    let map_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_SUNKEN
    };
    let grid_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::GRID
    };
    let road_color = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::PRIMARY_SOFT
    };
    let pin_color = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else {
        Token::ACCENT
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(8);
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

    let vp_rect = Rect::new(
        desc.rect.origin.x + PANEL_PADDING,
        desc.rect.origin.y + PANEL_PADDING,
        (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0),
        (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0),
    );
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    primitives.push(surface(vp_rect, INNER_RADIUS, map_bg, layer_z));

    // 瓦片分隔线与斜向主干道矢量示意。
    let mid_x = vp_rect.origin.x + vp_rect.width() * 0.5;
    let mid_y = vp_rect.origin.y + vp_rect.height() * 0.5;
    curve_stroke(
        [vp_rect.origin.x, mid_y],
        [vp_rect.origin.x + vp_rect.width(), mid_y],
        1.0,
        grid_color,
        layer_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [mid_x, vp_rect.origin.y],
        [mid_x, vp_rect.origin.y + vp_rect.height()],
        1.0,
        grid_color,
        layer_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [vp_rect.origin.x + 8.0, vp_rect.origin.y + vp_rect.height() - 10.0],
        [vp_rect.origin.x + vp_rect.width() - 8.0, vp_rect.origin.y + 12.0],
        2.0,
        road_color,
        layer_z,
        &mut primitives,
        &mut payloads,
    );

    // 地图定位标记点。
    let px = vp_rect.origin.x + vp_rect.width() * desc.pin_x.clamp(0.0, 1.0);
    let py = vp_rect.origin.y + vp_rect.height() * desc.pin_y.clamp(0.0, 1.0);
    let pin_rect = Rect::new(px - 6.0, py - 6.0, 12.0, 12.0);
    primitives.push(outlined(
        pin_rect,
        INNER_RADIUS,
        pin_color,
        panel_bg,
        1.5,
        0.0,
        glyph_z,
    ));

    let label_origin = Vec2::new(vp_rect.origin.x + 8.0, vp_rect.origin.y + 6.0);
    let quads = shape(&desc.location_label, label_origin, LABEL_FONT_SIZE);
    emit_glyphs(&quads, text_color, glyph_z, &mut primitives, &mut payloads);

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
            A11yNode::new(Role::Region, if desc.location_label.trim().is_empty() { "Map".to_owned() } else { desc.location_label.clone() }, desc.rect).with_focusable(!disabled).disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::map_control::{emit_map_control, MapControlDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_center_pin() {
        let desc = MapControlDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 140.0));
        assert_eq!(desc.location_label, "Map Viewport");
        assert_eq!(desc.pin_x, 0.5);
        assert_eq!(desc.pin_y, 0.5);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = MapControlDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 140.0));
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
                        counts.push(emit_map_control(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
