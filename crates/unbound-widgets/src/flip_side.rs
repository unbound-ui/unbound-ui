//! 双面翻转卡片容器（`FlipSide`）。
//!
//! 对齐 DevWinUI `FlipSide`：支持正面（`"Front Face"`）与背面（`"Back Face"`）切换状态、
//! 翻转指示胶囊与卡片表面区分，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const CARD_RADIUS: f32 = 8.0;
/// 内部面与指示徽章圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const INNER_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const CARD_PADDING: f32 = 8.0;
/// 卡片主标签字号（逻辑像素）。
const FACE_FONT_SIZE: f32 = 13.0;

/// 双面翻转卡片容器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct FlipSideDesc {
    /// 卡片外框矩形。
    pub rect: Rect,
    /// 正面内容标签。
    pub front_label: String,
    /// 背面内容标签。
    pub back_label: String,
    /// 当前是否翻转至背面。
    pub is_flipped: bool,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl FlipSideDesc {
    /// 创建双面翻转卡片容器描述符。
    #[must_use]
    pub fn new(rect: Rect, front_label: impl Into<String>, back_label: impl Into<String>) -> Self {
        Self {
            rect,
            front_label: front_label.into(),
            back_label: back_label.into(),
            is_flipped: false,
            label: "FlipSide".to_owned(),
            z: 710.0,
        }
    }

    /// 设置是否翻转至背面。
    #[must_use]
    pub const fn with_flipped(mut self, is_flipped: bool) -> Self {
        self.is_flipped = is_flipped;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 返回当前可见面的文本标签。
    #[must_use]
    pub fn active_face_label(&self) -> &str {
        if self.is_flipped {
            &self.back_label
        } else {
            &self.front_label
        }
    }

    /// 与 DevWinUI `FlipSide` 对齐的默认样例描述符（`"Front Face"` / `"Back Face"`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Front Face", "Back Face").with_flipped(false)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射双面翻转卡片图元（不含文本字形塑形）。
#[must_use]
pub fn emit_flip_side(node: u64, desc: &FlipSideDesc, state: ControlState) -> WidgetOutput {
    emit_flip_side_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射双面翻转卡片图元，并通过外部字形塑形回调绘制当前面文本。
#[must_use]
pub fn emit_flip_side_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &FlipSideDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
    let flipped = desc.is_flipped || state.selected;

    let outer_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let outer_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if flipped {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let face_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if flipped {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::SURFACE_RAISED
    };
    let indicator_bg = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else if flipped {
        Token::PRIMARY
    } else {
        Token::OUTLINE_STRONG
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(4);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        CARD_RADIUS,
        outer_bg,
        outer_border,
        1.0,
        0.0,
        base_z,
    ));

    let face_rect = Rect::new(
        desc.rect.origin.x + CARD_PADDING,
        desc.rect.origin.y + CARD_PADDING,
        (desc.rect.width() - CARD_PADDING * 2.0).max(0.0),
        (desc.rect.height() - CARD_PADDING * 2.0).max(0.0),
    );
    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    primitives.push(surface(face_rect, INNER_RADIUS, face_bg, layer_z));

    // 右上角正反面翻转状态指示胶囊。
    let badge_rect = Rect::new(
        (face_rect.origin.x + face_rect.width() - 22.0).max(face_rect.origin.x),
        face_rect.origin.y + 6.0,
        16.0,
        6.0,
    );
    primitives.push(surface(badge_rect, INNER_RADIUS, indicator_bg, glyph_z));

    let active_text = if flipped {
        &desc.back_label
    } else {
        &desc.front_label
    };
    let origin = Vec2::new(
        face_rect.origin.x + 10.0,
        face_rect.origin.y + (face_rect.height() - FACE_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(active_text, origin, FACE_FONT_SIZE);
    emit_glyphs(&quads, text_color, glyph_z, &mut primitives, &mut payloads);

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CARD_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [CARD_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(
                Role::Button,
                if desc.label.trim().is_empty() {
                    "Flip card".to_owned()
                } else {
                    desc.label.clone()
                },
                desc.rect,
            )
            .clickable()
            .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::flip_side::{emit_flip_side, FlipSideDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_toggles_front_and_back_faces() {
        let desc = FlipSideDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 84.0));
        assert_eq!(desc.active_face_label(), "Front Face");
        let flipped = desc.with_flipped(true);
        assert_eq!(flipped.active_face_label(), "Back Face");
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = FlipSideDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 84.0));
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
                        counts.push(emit_flip_side(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");

        let flipped = desc.with_flipped(true);
        let out = emit_flip_side(1, &flipped, ControlState::default());
        assert_eq!(out.primitives.len(), counts[0]);
    }
}
