//! 纯视口滚动呈现器（`ScrollPresenter`）。
//!
//! 对齐 WinUI 3 `ScrollPresenter`：作为无内置滚动条的纯视口内容承载容器，
//! 默认透明无边框（可经 `show_card_chrome` 按需开启卡片底板与边框），支持基于缩放因子的内容排版，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 视口容器与内容行圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const VIEWPORT_RADIUS: f32 = 4.0;
/// 视口内边距（逻辑像素）。
const VIEWPORT_PADDING: f32 = 6.0;
/// 内容行间距（逻辑像素）。
const ROW_GAP: f32 = 4.0;
/// 基准条目文本字号（逻辑像素）。
const BASE_FONT_SIZE: f32 = 13.0;
/// 基准单行高度（逻辑像素）。
const BASE_ROW_HEIGHT: f32 = 28.0;

/// 纯视口滚动呈现器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollPresenterDesc {
    /// 视口外框矩形。
    pub rect: Rect,
    /// 视口内承载的条目文本列表。
    pub items: Vec<String>,
    /// 视口内容缩放因子（`0.25..=4.0`）。
    pub zoom_factor: f32,
    /// 是否显式绘制卡片底板与外边框（默认 `false`，保持纯视口容器透明无边框）。
    pub show_card_chrome: bool,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl ScrollPresenterDesc {
    /// 创建纯视口滚动呈现器描述符。
    #[must_use]
    pub fn new(rect: Rect, items: Vec<String>) -> Self {
        Self {
            rect,
            items,
            zoom_factor: 1.0,
            show_card_chrome: false,
            z: 100.0,
        }
    }

    /// 设置是否显式绘制卡片底板与外边框（默认 `false`）。
    #[must_use]
    pub const fn with_card_chrome(mut self, show: bool) -> Self {
        self.show_card_chrome = show;
        self
    }

    /// 设置视口缩放因子（自动钳制到 `0.25..=4.0`）。
    #[must_use]
    pub fn with_zoom_factor(mut self, zoom_factor: f32) -> Self {
        self.zoom_factor = zoom_factor.clamp(0.25, 4.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（3 行视口内容，缩放因子 `1.0`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                "Viewport Row 1".to_owned(),
                "Viewport Row 2".to_owned(),
                "Viewport Row 3".to_owned(),
            ],
        )
        .with_zoom_factor(1.0)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射纯视口滚动呈现器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_scroll_presenter(
    node: u64,
    desc: &ScrollPresenterDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_scroll_presenter_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射纯视口滚动呈现器图元，并通过外部字形塑形回调绘制视口内容文本。
#[must_use]
pub fn emit_scroll_presenter_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ScrollPresenterDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let (viewport_bg, viewport_border, viewport_border_width) = if desc.show_card_chrome {
        let bg = if disabled {
            Token::CONTROL_DISABLED_BG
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
        (bg, border, 1.0)
    } else {
        // 纯视口滚动容器默认透明无边框，保留外框图元槽位以维持 24 态恒定图元数。
        (Token::NONE, Token::NONE, 0.0)
    };
    let row_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let item_count = desc.items.len();
    let mut primitives = Vec::with_capacity(2 + item_count);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        VIEWPORT_RADIUS,
        viewport_bg,
        viewport_border,
        viewport_border_width,
        0.0,
        base_z,
    ));

    let inner_x = desc.rect.origin.x + VIEWPORT_PADDING;
    let inner_y = desc.rect.origin.y + VIEWPORT_PADDING;
    let inner_w = (desc.rect.width() - VIEWPORT_PADDING * 2.0).max(0.0);
    let inner_h = (desc.rect.height() - VIEWPORT_PADDING * 2.0).max(0.0);

    let zoom = desc.zoom_factor.clamp(0.25, 4.0);
    let target_row_h = BASE_ROW_HEIGHT * zoom;
    let font_size = (BASE_FONT_SIZE * zoom).clamp(10.0, 28.0);
    let total_gap = ROW_GAP * item_count.saturating_sub(1) as f32;
    let usable_h = (inner_h - total_gap).max(0.0);
    let row_h = if item_count > 0 && usable_h > 0.0 {
        (usable_h / item_count as f32).min(target_row_h)
    } else {
        target_row_h
    };

    let row_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for (index, label) in desc.items.iter().enumerate() {
        let row_y = inner_y + index as f32 * (row_h + ROW_GAP);
        let row_rect = Rect::new(inner_x, row_y, inner_w, row_h);
        primitives.push(surface(row_rect, VIEWPORT_RADIUS, row_bg, row_z));

        let origin = Vec2::new(
            row_rect.origin.x + 8.0,
            row_rect.origin.y + (row_h - font_size).max(0.0) * 0.5,
        );
        let quads = shape(label, origin, font_size);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, VIEWPORT_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [VIEWPORT_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some({
            let mut node = A11yNode::new(Role::ScrollView, "Scroll presenter", desc.rect)
                .disabled(disabled)
                .with_focusable(!disabled);
            if !disabled {
                node = node.with_actions(A11yActions::from_iter([
                    A11yAction::Focus,
                    A11yAction::ScrollIntoView,
                ]));
            }
            node
        }),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::scroll_presenter::{ScrollPresenterDesc, emit_scroll_presenter};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_has_three_rows_and_unit_zoom() {
        let desc = ScrollPresenterDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 108.0));
        assert_eq!(
            desc.items,
            vec!["Viewport Row 1", "Viewport Row 2", "Viewport Row 3"]
        );
        assert_eq!(desc.zoom_factor, 1.0);
        assert!(!desc.show_card_chrome);
    }

    #[test]
    fn scroll_presenter_is_transparent_by_default_and_supports_card_chrome_opt_in() {
        use unbound_theme::Token;

        let rect = Rect::new(0.0, 0.0, 220.0, 108.0);
        let default_desc = ScrollPresenterDesc::default_parity(rect);
        let default_out = emit_scroll_presenter(1, &default_desc, ControlState::default());
        assert_eq!(
            default_out.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(
            default_out.primitives[0].border_token_or_tex,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(default_out.primitives[0].border_width(), 0.0);

        let card_desc = default_desc.with_card_chrome(true);
        let card_out = emit_scroll_presenter(1, &card_desc, ControlState::default());
        assert_eq!(card_out.primitives.len(), default_out.primitives.len());
        assert_eq!(
            card_out.primitives[0].fill_token_or_uv,
            u32::from(Token::CARD_BG.raw())
        );
        assert_eq!(
            card_out.primitives[0].border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
        assert_eq!(card_out.primitives[0].border_width(), 1.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = ScrollPresenterDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 108.0));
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
                        counts.push(emit_scroll_presenter(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
