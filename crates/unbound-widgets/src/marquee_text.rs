//! 跑马灯滚动文本（`MarqueeText`）。
//!
//! 对齐 WCT `MarqueeText`：以固定容器承载水平滚动偏移文本，支持速度与偏移配置，
//! 并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const BAR_RADIUS: f32 = 4.0;
/// 水平内边距（逻辑像素）。
const BAR_PADDING_X: f32 = 10.0;
/// 跑马灯文本字号（逻辑像素）。
const TEXT_FONT_SIZE: f32 = 13.0;

/// 跑马灯滚动文本的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct MarqueeTextDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 滚动展示文本。
    pub text: String,
    /// 当前水平滚动偏移量（逻辑像素，非负）。
    pub offset_px: f32,
    /// 滚动速度（逻辑像素/秒）。
    pub speed_px_per_sec: f32,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl MarqueeTextDesc {
    /// 创建跑马灯滚动文本描述符。
    #[must_use]
    pub fn new(rect: Rect, text: impl Into<String>) -> Self {
        Self {
            rect,
            text: text.into(),
            offset_px: 0.0,
            speed_px_per_sec: 32.0,
            label: "MarqueeText".to_owned(),
            z: 710.0,
        }
    }

    /// 设置当前水平滚动偏移量。
    #[must_use]
    pub fn with_offset_px(mut self, offset_px: f32) -> Self {
        self.offset_px = offset_px.max(0.0);
        self
    }

    /// 设置滚动速度（逻辑像素/秒）。
    #[must_use]
    pub fn with_speed(mut self, speed_px_per_sec: f32) -> Self {
        self.speed_px_per_sec = speed_px_per_sec.max(0.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 计算应用水平偏移后的文本绘制起点。
    #[must_use]
    pub fn text_origin(&self) -> Vec2 {
        Vec2::new(
            self.rect.origin.x + BAR_PADDING_X - self.offset_px.max(0.0),
            self.rect.origin.y + (self.rect.height() - TEXT_FONT_SIZE).max(0.0) * 0.5,
        )
    }

    /// 与 WCT `MarqueeText` 对齐的默认样例描述符。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "Now Playing — Unbound UI")
            .with_offset_px(0.0)
            .with_speed(32.0)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射跑马灯滚动文本图元（不含文本字形塑形）。
#[must_use]
pub fn emit_marquee_text(node: u64, desc: &MarqueeTextDesc, state: ControlState) -> WidgetOutput {
    emit_marquee_text_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射跑马灯滚动文本图元，并通过外部字形塑形回调绘制跑马灯文本。
#[must_use]
pub fn emit_marquee_text_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &MarqueeTextDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CARD_BG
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
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(2);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        BAR_RADIUS,
        bg,
        border,
        1.0,
        0.0,
        base_z,
    ));

    let origin = desc.text_origin();
    let clip_left = desc.rect.origin.x + 2.0;
    let clip_right = desc.rect.max().x - 2.0;
    let quads: Vec<GlyphQuad> = shape(&desc.text, origin, TEXT_FONT_SIZE)
        .into_iter()
        .filter(|q| q.rect.origin.x >= clip_left && q.rect.max().x <= clip_right)
        .collect();
    emit_glyphs(
        &quads,
        text_color,
        base_z.saturating_add(1),
        &mut primitives,
        &mut payloads,
    );

    primitives.push(focus_ring(
        desc.rect,
        BAR_RADIUS,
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
                    radii: [BAR_RADIUS; 4],
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Label, desc.text.clone(), desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::marquee_text::{emit_marquee_text, MarqueeTextDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_text_and_offset() {
        let desc = MarqueeTextDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 32.0));
        assert_eq!(desc.text, "Now Playing — Unbound UI");
        assert_eq!(desc.offset_px, 0.0);
        let shifted = desc.with_offset_px(16.0);
        assert_eq!(shifted.text_origin().x, -6.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = MarqueeTextDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 32.0));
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
                        counts.push(emit_marquee_text(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
