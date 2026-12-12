//! 双段式状态徽章（`Shield`）。
//!
//! 对齐 DevWinUI `Shield`：采用 Shields.io 风格左右双段徽章结构，
//! 左段呈现主题标签（如 `"build"`），右段呈现语义状态高亮（如 `"passing"`），
//! 并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 徽章外框与右段圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const SHIELD_RADIUS: f32 = 4.0;
/// 内部拼缝直角圆角半径（`0.0`）。
const SHARP_RADIUS: f32 = 0.0;
/// 徽章文本字号（逻辑像素）。
const SHIELD_FONT_SIZE: f32 = 12.0;

/// 双段式状态徽章描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ShieldDesc {
    /// 徽章外框矩形。
    pub rect: Rect,
    /// 左段主题标签文本。
    pub subject: String,
    /// 右段语义状态文本。
    pub status: String,
    /// 左段占比（`0.2..=0.8`）。
    pub split_ratio: f32,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl ShieldDesc {
    /// 创建双段式状态徽章描述符。
    #[must_use]
    pub fn new(rect: Rect, subject: impl Into<String>, status: impl Into<String>) -> Self {
        Self {
            rect,
            subject: subject.into(),
            status: status.into(),
            split_ratio: 0.45,
            label: "Shield".to_owned(),
            z: 710.0,
        }
    }

    /// 设置左段宽度占比（自动钳制到 `0.2..=0.8`）。
    #[must_use]
    pub fn with_split_ratio(mut self, split_ratio: f32) -> Self {
        self.split_ratio = split_ratio.clamp(0.2, 0.8);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 计算左段与右段的子矩形。
    #[must_use]
    pub fn segment_rects(&self) -> (Rect, Rect) {
        let inner_x = self.rect.origin.x + 1.0;
        let inner_y = self.rect.origin.y + 1.0;
        let inner_w = (self.rect.width() - 2.0).max(0.0);
        let inner_h = (self.rect.height() - 2.0).max(0.0);
        let left_w = inner_w * self.split_ratio.clamp(0.2, 0.8);
        let right_w = (inner_w - left_w).max(0.0);
        (
            Rect::new(inner_x, inner_y, left_w, inner_h),
            Rect::new(inner_x + left_w, inner_y, right_w, inner_h),
        )
    }

    /// 与 DevWinUI `Shield` 对齐的默认样例描述符（`"build"` / `"passing"`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "build", "passing").with_split_ratio(0.45)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射双段式状态徽章图元（不含文本字形塑形）。
#[must_use]
pub fn emit_shield(node: u64, desc: &ShieldDesc, state: ControlState) -> WidgetOutput {
    emit_shield_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射双段式状态徽章图元，并通过外部字形塑形回调绘制左右双段文本。
#[must_use]
pub fn emit_shield_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ShieldDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let frame_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let left_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::SURFACE_SUNKEN
    };
    let right_bg = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else if state.selected {
        Token::PRIMARY
    } else if desc.status.eq_ignore_ascii_case("failing")
        || desc.status.eq_ignore_ascii_case("failed")
        || desc.status.eq_ignore_ascii_case("error")
    {
        Token::ERROR
    } else if desc.status.eq_ignore_ascii_case("warning")
        || desc.status.eq_ignore_ascii_case("warn")
        || desc.status.eq_ignore_ascii_case("pending")
    {
        Token::WARNING
    } else {
        Token::SUCCESS
    };
    let left_text = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let right_text = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::ON_PRIMARY
    };

    let (left_rect, right_rect) = desc.segment_rects();
    let mut primitives = Vec::with_capacity(4);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        SHIELD_RADIUS,
        left_bg,
        frame_border,
        1.0,
        0.0,
        base_z,
    ));

    let seg_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    primitives.push(surface(left_rect, SHARP_RADIUS, left_bg, seg_z));
    primitives.push(surface(right_rect, SHARP_RADIUS, right_bg, seg_z));

    let left_origin = Vec2::new(
        left_rect.origin.x + 8.0,
        left_rect.origin.y + (left_rect.height() - SHIELD_FONT_SIZE).max(0.0) * 0.5,
    );
    let left_quads = shape(&desc.subject, left_origin, SHIELD_FONT_SIZE);
    emit_glyphs(&left_quads, left_text, text_z, &mut primitives, &mut payloads);

    let right_origin = Vec2::new(
        right_rect.origin.x + 8.0,
        right_rect.origin.y + (right_rect.height() - SHIELD_FONT_SIZE).max(0.0) * 0.5,
    );
    let right_quads = shape(&desc.status, right_origin, SHIELD_FONT_SIZE);
    emit_glyphs(
        &right_quads,
        right_text,
        text_z,
        &mut primitives,
        &mut payloads,
    );

    primitives.push(focus_ring(
        desc.rect,
        SHIELD_RADIUS,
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
                    radii: [SHIELD_RADIUS; 4],
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(
                Role::Label,
                format!("{}: {}", desc.subject, desc.status),
                desc.rect,
            )
            .disabled(disabled),
        ),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::shield::{emit_shield, ShieldDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_splits_subject_and_status() {
        let desc = ShieldDesc::default_parity(Rect::new(0.0, 0.0, 156.0, 26.0));
        assert_eq!(desc.subject, "build");
        assert_eq!(desc.status, "passing");
        let (left, right) = desc.segment_rects();
        assert!(left.width() > 0.0 && right.width() > 0.0);
        assert!((left.origin.x + left.width() - right.origin.x).abs() < 0.01);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = ShieldDesc::default_parity(Rect::new(0.0, 0.0, 156.0, 26.0));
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
                        counts.push(emit_shield(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
