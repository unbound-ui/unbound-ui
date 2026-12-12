//! 角落可堆叠通知卡片（`Growl`）。
//!
//! 对齐 DevWinUI `Growl`：提供左侧严重度色条、主标题、正文摘要与右上角关闭按钮槽位，
//! 并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, focus_ring, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 通知卡片外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const CARD_RADIUS: f32 = 8.0;
/// 严重度色条与关闭按钮圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const INNER_RADIUS: f32 = 4.0;
/// 左侧严重度色条宽度（逻辑像素）。
const SEVERITY_BAR_WIDTH: f32 = 4.0;
/// 关闭按钮槽位尺寸（逻辑像素）。
const CLOSE_SIZE: f32 = 20.0;
/// 标题字号（逻辑像素）。
const TITLE_FONT_SIZE: f32 = 13.0;
/// 正文字号（逻辑像素）。
const BODY_FONT_SIZE: f32 = 12.0;

/// 通知卡片严重度语义级别。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GrowlSeverity {
    /// 常规信息提示。
    #[default]
    Info,
    /// 成功完成反馈。
    Success,
    /// 警告提醒。
    Warning,
    /// 错误告警。
    Error,
}

impl GrowlSeverity {
    /// 映射到对应的主题强调色令牌。
    #[must_use]
    pub const fn accent_token(self) -> Token {
        match self {
            Self::Info => Token::PRIMARY,
            Self::Success => Token::SUCCESS,
            Self::Warning => Token::WARNING,
            Self::Error => Token::ERROR,
        }
    }
}

/// 角落可堆叠通知卡片描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct GrowlDesc {
    /// 卡片外框矩形。
    pub rect: Rect,
    /// 通知严重度级别。
    pub severity: GrowlSeverity,
    /// 通知主标题。
    pub title: String,
    /// 通知正文内容。
    pub message: String,
    /// 无障碍名称。
    pub label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl GrowlDesc {
    /// 创建角落通知卡片描述符。
    #[must_use]
    pub fn new(
        rect: Rect,
        severity: GrowlSeverity,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            rect,
            severity,
            title: title.into(),
            message: message.into(),
            label: "Growl".to_owned(),
            z: 710.0,
        }
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 与 DevWinUI `Growl` 对齐的默认样例描述符（`"Build Succeeded"` / `"0 warnings"`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, GrowlSeverity::Success, "Build Succeeded", "0 warnings")
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射角落通知卡片图元（不含文本字形塑形）。
#[must_use]
pub fn emit_growl(node: u64, desc: &GrowlDesc, state: ControlState) -> WidgetOutput {
    emit_growl_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射角落通知卡片图元，并通过外部字形塑形回调绘制标题与正文。
#[must_use]
pub fn emit_growl_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &GrowlDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let card_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::OVERLAY_BG
    };
    let card_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let severity_color = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else {
        desc.severity.accent_token()
    };
    let close_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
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

    let mut primitives = Vec::with_capacity(6);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        CARD_RADIUS,
        card_bg,
        card_border,
        1.0,
        4.0,
        base_z,
    ));

    let layer_z = base_z.saturating_add(1);
    let glyph_z = base_z.saturating_add(2);

    // 左侧严重度状态色条。
    let bar_rect = Rect::new(
        desc.rect.origin.x + 6.0,
        desc.rect.origin.y + 8.0,
        SEVERITY_BAR_WIDTH,
        (desc.rect.height() - 16.0).max(0.0),
    );
    primitives.push(surface(bar_rect, INNER_RADIUS, severity_color, layer_z));

    // 右上角关闭按钮槽位与叉号图标。
    let close_rect = Rect::new(
        (desc.rect.origin.x + desc.rect.width() - CLOSE_SIZE - 8.0).max(desc.rect.origin.x),
        desc.rect.origin.y + 8.0,
        CLOSE_SIZE,
        CLOSE_SIZE,
    );
    primitives.push(outlined(
        close_rect,
        INNER_RADIUS,
        close_bg,
        card_border,
        1.0,
        0.0,
        layer_z,
    ));
    let cx = close_rect.origin.x + close_rect.width() * 0.5;
    let cy = close_rect.origin.y + close_rect.height() * 0.5;
    curve_stroke(
        [cx - 3.5, cy - 3.5],
        [cx + 3.5, cy + 3.5],
        1.25,
        title_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [cx + 3.5, cy - 3.5],
        [cx - 3.5, cy + 3.5],
        1.25,
        title_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let text_x = desc.rect.origin.x + 18.0;
    let title_quads = shape(
        &desc.title,
        Vec2::new(text_x, desc.rect.origin.y + 12.0),
        TITLE_FONT_SIZE,
    );
    emit_glyphs(
        &title_quads,
        title_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    let body_quads = shape(
        &desc.message,
        Vec2::new(text_x, desc.rect.origin.y + 34.0),
        BODY_FONT_SIZE,
    );
    emit_glyphs(
        &body_quads,
        body_color,
        glyph_z,
        &mut primitives,
        &mut payloads,
    );

    primitives.push(focus_ring(
        desc.rect,
        CARD_RADIUS,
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
                    radii: [CARD_RADIUS; 4],
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(A11yNode::new(Role::Status, desc.title.clone(), desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::growl::{emit_growl, GrowlDesc, GrowlSeverity};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_build_succeeded_growl() {
        let desc = GrowlDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 68.0));
        assert_eq!(desc.severity, GrowlSeverity::Success);
        assert_eq!(desc.title, "Build Succeeded");
        assert_eq!(desc.message, "0 warnings");
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = GrowlDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 68.0));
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
                        counts.push(emit_growl(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
