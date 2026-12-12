//! Rive 矢量动画宿主播放器（`RivePlayer`）。
//!
//! 对齐 WCT Labs `RivePlayer`：提供 Rive 画板预览舞台、状态机名称标签（默认 `"StateMachine"`）
//! 与播放状态指示徽章，并在 24 态下维持恒定图元数。

use std::f32::consts::TAU;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{
    arc_stroke, curve_stroke, focus_ring, glyphs as emit_glyphs, outlined, surface,
};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 内部舞台与状态胶囊圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const INNER_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 8.0;
/// 状态机标签字号（逻辑像素）。
const LABEL_FONT_SIZE: f32 = 12.0;

/// Rive 矢量动画宿主播放器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct RivePlayerDesc {
    /// 播放器外框矩形。
    pub rect: Rect,
    /// 当前绑定的 Rive 状态机名称。
    pub state_machine: String,
    /// 当前是否处于播放状态。
    pub is_playing: bool,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl RivePlayerDesc {
    /// 创建 Rive 矢量动画宿主播放器描述符。
    #[must_use]
    pub fn new(rect: Rect, state_machine: impl Into<String>) -> Self {
        Self {
            rect,
            state_machine: state_machine.into(),
            is_playing: true,
            label: "RivePlayer".to_owned(),
            z: 710.0,
        }
    }

    /// 设置播放状态。
    #[must_use]
    pub const fn with_playing(mut self, is_playing: bool) -> Self {
        self.is_playing = is_playing;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 与 WCT Labs `RivePlayer` 对齐的默认样例描述符（`"StateMachine"`，播放态）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "StateMachine").with_playing(true)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射 Rive 矢量动画宿主播放器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_rive_player(node: u64, desc: &RivePlayerDesc, state: ControlState) -> WidgetOutput {
    emit_rive_player_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射 Rive 矢量动画宿主播放器图元，并通过外部字形塑形回调绘制状态机名称。
#[must_use]
pub fn emit_rive_player_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &RivePlayerDesc,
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
    let stage_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_SUNKEN
    };
    let rig_color = if disabled {
        Token::TEXT_DISABLED
    } else if pressed {
        Token::PRIMARY_PRESSED
    } else {
        Token::PRIMARY
    };
    let status_dot = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else if desc.is_playing {
        Token::SUCCESS
    } else {
        Token::WARNING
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

    let stage_rect = Rect::new(
        desc.rect.origin.x + PANEL_PADDING,
        desc.rect.origin.y + PANEL_PADDING,
        (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0),
        (desc.rect.height() - PANEL_PADDING * 2.0 - 22.0).max(0.0),
    );
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    primitives.push(surface(stage_rect, INNER_RADIUS, stage_bg, layer_z));

    // 舞台中央 Rive 骨骼/节点矢量示意。
    let cx = stage_rect.origin.x + stage_rect.width() * 0.5;
    let cy = stage_rect.origin.y + stage_rect.height() * 0.5;
    let r = (stage_rect.height() * 0.3).max(8.0);
    arc_stroke(
        [cx, cy],
        r,
        0.0,
        TAU,
        1.75,
        rig_color,
        1.0,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [cx - r * 0.5, cy + r * 0.3],
        [cx, cy - r * 0.4],
        1.5,
        rig_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [cx, cy - r * 0.4],
        [cx + r * 0.5, cy + r * 0.3],
        1.5,
        rig_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    // 底部播放状态指示点与状态机名称标签。
    let footer_y = stage_rect.origin.y + stage_rect.height() + 6.0;
    let dot_rect = Rect::new(desc.rect.origin.x + PANEL_PADDING, footer_y + 3.0, 8.0, 8.0);
    primitives.push(surface(dot_rect, INNER_RADIUS, status_dot, glyph_z));

    let label_origin = Vec2::new(desc.rect.origin.x + PANEL_PADDING + 14.0, footer_y);
    let quads = shape(&desc.state_machine, label_origin, LABEL_FONT_SIZE);
    emit_glyphs(&quads, text_color, glyph_z, &mut primitives, &mut payloads);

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
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [PANEL_RADIUS; 4],
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(Role::Group, desc.state_machine.clone(), desc.rect).disabled(disabled),
        ),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::rive_player::{emit_rive_player, RivePlayerDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_state_machine_and_playing() {
        let desc = RivePlayerDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 100.0));
        assert_eq!(desc.state_machine, "StateMachine");
        assert!(desc.is_playing);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = RivePlayerDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 100.0));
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
                        counts.push(emit_rive_player(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");

        let paused = desc.with_playing(false);
        let output = emit_rive_player(1, &paused, ControlState::default());
        assert_eq!(output.primitives.len(), counts[0]);
    }
}
