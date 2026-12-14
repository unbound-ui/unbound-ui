//! 嵌入式 Web 视图宿主表面（`WebView2`）。
//!
//! 对齐 WinUI 3 `WebView2`（归类为 `HostOrHardwareDependent`）：
//! 提供嵌入式浏览器宿主表面占位、地址栏预览条与视口区域，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 内部地址栏与视口圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const INNER_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 8.0;
/// 地址栏预览条高度（逻辑像素）。
const ADDRESS_BAR_HEIGHT: f32 = 24.0;
/// 地址栏字号（逻辑像素）。
const URL_FONT_SIZE: f32 = 12.0;
/// 状态说明字号（逻辑像素）。
const STATUS_FONT_SIZE: f32 = 13.0;

/// 嵌入式 Web 视图宿主描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct WebView2Desc {
    /// 宿主表面外框矩形。
    pub rect: Rect,
    /// 当前目标地址字符串。
    pub source_url: String,
    /// 宿主视口占位说明文本。
    pub status_label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl WebView2Desc {
    /// 创建嵌入式 Web 视图宿主描述符。
    #[must_use]
    pub fn new(
        rect: Rect,
        source_url: impl Into<String>,
        status_label: impl Into<String>,
    ) -> Self {
        Self {
            rect,
            source_url: source_url.into(),
            status_label: status_label.into(),
            z: 100.0,
        }
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（`"https://example.invalid"` / `"WebView2 Host Surface"`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, "https://example.invalid", "WebView2 Host Surface")
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射嵌入式 Web 视图宿主表面图元（不含文本字形塑形）。
#[must_use]
pub fn emit_web_view_2(node: u64, desc: &WebView2Desc, state: ControlState) -> WidgetOutput {
    emit_web_view_2_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射嵌入式 Web 视图宿主表面图元，并通过外部字形塑形回调绘制地址与状态文本。
#[must_use]
pub fn emit_web_view_2_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &WebView2Desc,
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
    let bar_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::INPUT_BG
    };
    let bar_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    let viewport_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_SUNKEN
    };
    let url_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let status_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(4);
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

    let inner_x = desc.rect.origin.x + PANEL_PADDING;
    let inner_y = desc.rect.origin.y + PANEL_PADDING;
    let inner_w = (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0);
    let bar_h = ADDRESS_BAR_HEIGHT.min((desc.rect.height() - PANEL_PADDING * 2.0).max(0.0));
    let layer_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);

    let bar_rect = Rect::new(inner_x, inner_y, inner_w, bar_h);
    primitives.push(outlined(
        bar_rect,
        INNER_RADIUS,
        bar_bg,
        bar_border,
        1.0,
        0.0,
        layer_z,
    ));

    let url_origin = Vec2::new(
        bar_rect.origin.x + 8.0,
        bar_rect.origin.y + (bar_h - URL_FONT_SIZE).max(0.0) * 0.5,
    );
    let url_quads = shape(&desc.source_url, url_origin, URL_FONT_SIZE);
    emit_glyphs(
        &url_quads,
        url_color,
        text_z,
        &mut primitives,
        &mut payloads,
    );

    let vp_y = inner_y + bar_h + 6.0;
    let vp_h = (desc.rect.origin.y + desc.rect.height() - PANEL_PADDING - vp_y).max(0.0);
    let vp_rect = Rect::new(inner_x, vp_y, inner_w, vp_h);
    primitives.push(surface(vp_rect, INNER_RADIUS, viewport_bg, layer_z));

    let status_origin = Vec2::new(
        vp_rect.origin.x + 10.0,
        vp_rect.origin.y + (vp_h - STATUS_FONT_SIZE).max(0.0) * 0.5,
    );
    let status_quads = shape(&desc.status_label, status_origin, STATUS_FONT_SIZE);
    emit_glyphs(
        &status_quads,
        status_color,
        text_z,
        &mut primitives,
        &mut payloads,
    );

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
            A11yNode::new(Role::Region, if desc.status_label.trim().is_empty() { "Web view".to_owned() } else { desc.status_label.clone() }, desc.rect).with_focusable(!disabled).disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::web_view_2::{emit_web_view_2, WebView2Desc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_url_and_status() {
        let desc = WebView2Desc::default_parity(Rect::new(0.0, 0.0, 260.0, 140.0));
        assert_eq!(desc.source_url, "https://example.invalid");
        assert_eq!(desc.status_label, "WebView2 Host Surface");
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = WebView2Desc::default_parity(Rect::new(0.0, 0.0, 260.0, 140.0));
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
                        counts.push(emit_web_view_2(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
