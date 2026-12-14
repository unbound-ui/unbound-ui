//! Win11 PowerToys 风格快捷键帽组合展示（`ShortcutKeyVisual`）。
//!
//! 对齐 PowerToys `ShortcutControl / KeyVisual`：以带底托厚度的立体键帽与 `+`
//! 连接符展示快捷键组合（如 `Win + Shift + T`），在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{normalize_key_label, HitRegion, KeyDisplayDialect, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 快捷键容器与立体键帽圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const CAP_RADIUS: f32 = 4.0;
/// 键帽之间的连接区宽度（逻辑像素）。
const PLUS_GAP: f32 = 12.0;
/// 立体键帽底部托盘偏移厚度（逻辑像素）。
const CAP_DEPTH: f32 = 2.0;
/// 连接符 `+` 描边线宽（逻辑像素）。
const PLUS_STROKE: f32 = 1.25;
/// 键帽文本字号（逻辑像素）。
const KEY_FONT_SIZE: f32 = 12.0;

/// 快捷键帽组合视图描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutKeyVisualDesc {
    /// 控件外框矩形。
    pub rect: Rect,
    /// 按顺序展示的按键标签列表。
    pub keys: Vec<String>,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl ShortcutKeyVisualDesc {
    /// 创建快捷键帽组合视图描述符（复用 `unbound_input::KeyDisplayDialect` 标准化键名）。
    #[must_use]
    pub fn new(rect: Rect, keys: Vec<String>) -> Self {
        Self::new_with_dialect(rect, keys, KeyDisplayDialect::host_default())
    }

    /// 按显式指定的 [`KeyDisplayDialect`] 创建快捷键帽组合视图描述符。
    #[must_use]
    pub fn new_with_dialect(rect: Rect, keys: Vec<String>, dialect: KeyDisplayDialect) -> Self {
        let normalized = keys
            .into_iter()
            .map(|k| normalize_key_label(&k, dialect))
            .collect();
        Self {
            rect,
            keys: normalized,
            z: 100.0,
        }
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（适配 `180x36`，展示 `["Win", "Shift", "T"]`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new_with_dialect(
            rect,
            vec!["Meta".to_owned(), "Shift".to_owned(), "T".to_owned()],
            KeyDisplayDialect::Windows,
        )
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射快捷键帽组合图元（不含文本字形塑形）。
#[must_use]
pub fn emit_shortcut_key_visual(
    node: u64,
    desc: &ShortcutKeyVisualDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_shortcut_key_visual_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射快捷键帽组合图元，并通过外部字形塑形回调绘制键帽文字。
#[must_use]
pub fn emit_shortcut_key_visual_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ShortcutKeyVisualDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let slot_bg = if disabled {
        Token::NONE
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if hovered {
        Token::HOVER
    } else {
        Token::NONE
    };
    let cap_base = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::CONTROL_STROKE_STRONG
    };
    let cap_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CARD_BG
    };
    let cap_border = if disabled {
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
    let plus_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let count = desc.keys.len();
    let plus_count = count.saturating_sub(1);
    let mut primitives = Vec::with_capacity(2 + count * 2 + plus_count * 2);
    let mut payloads = Vec::with_capacity(plus_count * 2);

    primitives.push(surface(desc.rect, CAP_RADIUS, slot_bg, base_z));

    let pad_x = 4.0;
    let pad_y = 4.0;
    let inner_x = desc.rect.origin.x + pad_x;
    let inner_y = desc.rect.origin.y + pad_y;
    let inner_w = (desc.rect.width() - pad_x * 2.0).max(0.0);
    let cap_h = (desc.rect.height() - pad_y * 2.0 - CAP_DEPTH).max(0.0);

    let total_gap = PLUS_GAP * plus_count as f32;
    let cap_w = if count > 0 {
        ((inner_w - total_gap) / count as f32).max(0.0)
    } else {
        0.0
    };

    let base_cap_z = base_z.saturating_add(1);
    let face_z = base_z.saturating_add(2);
    let text_z = base_z.saturating_add(3);
    let press_shift = if pressed { 1.0 } else { 0.0 };

    for (idx, key) in desc.keys.iter().enumerate() {
        let kx = inner_x + idx as f32 * (cap_w + PLUS_GAP);
        let base_rect = Rect::new(kx, inner_y + CAP_DEPTH, cap_w, cap_h);
        let face_rect = Rect::new(kx, inner_y + press_shift, cap_w, cap_h);

        primitives.push(surface(base_rect, CAP_RADIUS, cap_base, base_cap_z));
        primitives.push(outlined(
            face_rect,
            CAP_RADIUS,
            cap_bg,
            cap_border,
            1.0,
            0.0,
            face_z,
        ));

        let origin = Vec2::new(
            face_rect.origin.x + 8.0,
            face_rect.origin.y + (face_rect.height() - KEY_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(key, origin, KEY_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);

        if idx + 1 < count {
            let px = kx + cap_w + PLUS_GAP * 0.5;
            let py = inner_y + cap_h * 0.5;
            let arm = 3.0;
            curve_stroke(
                [px - arm, py],
                [px + arm, py],
                PLUS_STROKE,
                plus_color,
                face_z,
                &mut primitives,
                &mut payloads,
            );
            curve_stroke(
                [px, py - arm],
                [px, py + arm],
                PLUS_STROKE,
                plus_color,
                face_z,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CAP_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [CAP_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(
            A11yNode::new(Role::Label, { let k = desc.keys.join(" + "); if k.trim().is_empty() { "Shortcut".to_owned() } else { k } }, desc.rect).disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::shortcut_key_visual::{emit_shortcut_key_visual, ShortcutKeyVisualDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_displays_win_shift_t_keycaps() {
        let desc = ShortcutKeyVisualDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 36.0));
        assert_eq!(desc.keys, vec!["Win", "Shift", "T"]);
        let output = emit_shortcut_key_visual(1, &desc, ControlState::default());
        assert_eq!(output.payloads.len(), 4);
        assert_eq!(output.primitives.len(), 11);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = ShortcutKeyVisualDesc::default_parity(Rect::new(0.0, 0.0, 180.0, 36.0));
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
                        counts.push(emit_shortcut_key_visual(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
