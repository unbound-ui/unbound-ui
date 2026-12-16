//! 经典滚动视图容器（`ScrollViewer`）。
//!
//! 对齐 WinUI 3 `ScrollViewer`：默认提供透明无边框视口容器（可经 `show_card_chrome` 按需开启
//! `CARD_BG`/`CARD_BORDER` 卡片态）、内部滚动内容行以及右侧经典垂直滚动轨道与滑块，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器与滚动条圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const CONTAINER_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const CONTAINER_PADDING: f32 = 6.0;
/// 右侧滚动轨道宽度（逻辑像素）。
const SCROLLBAR_TRACK_WIDTH: f32 = 8.0;
/// 内容区与滚动轨道之间的间距（逻辑像素）。
const SCROLLBAR_GAP: f32 = 6.0;
/// 滚动滑块最小高度（逻辑像素）。
const MIN_THUMB_HEIGHT: f32 = 24.0;
/// 条目文本字号（逻辑像素）。
const ITEM_FONT_SIZE: f32 = 13.0;
/// 默认单行高度（逻辑像素）。
const DEFAULT_ROW_HEIGHT: f32 = 26.0;
/// 条目行间距（逻辑像素）。
const ROW_GAP: f32 = 4.0;

/// 经典滚动视图容器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollViewerDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 可滚动内容行列表。
    pub items: Vec<String>,
    /// 垂直滚动进度比例（`0.0..=1.0`）。
    pub scroll_ratio: f32,
    /// 是否显式绘制卡片底板与外边框（默认 `false`，保持纯滚动容器透明无边框）。
    pub show_card_chrome: bool,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl ScrollViewerDesc {
    /// 创建经典滚动视图容器描述符。
    #[must_use]
    pub fn new(rect: Rect, items: Vec<String>) -> Self {
        Self {
            rect,
            items,
            scroll_ratio: 0.0,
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

    /// 设置垂直滚动进度比例（自动钳制到 `0.0..=1.0`）。
    #[must_use]
    pub fn with_scroll_ratio(mut self, scroll_ratio: f32) -> Self {
        self.scroll_ratio = scroll_ratio.clamp(0.0, 1.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（4 行内容，初始滚动比例 `0.0`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            vec![
                "Row 1".to_owned(),
                "Row 2".to_owned(),
                "Row 3".to_owned(),
                "Row 4".to_owned(),
            ],
        )
        .with_scroll_ratio(0.0)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 解析滚动容器在默认透明态与 `show_card_chrome` 卡片态下的 `(背景令牌, 边框令牌, 描边宽度)`。
pub(crate) fn scroll_card_chrome_tokens(
    show_card_chrome: bool,
    state: ControlState,
) -> (Token, Token, f32) {
    if !show_card_chrome {
        // 纯滚动容器默认透明无边框，保留外框图元槽位以维持 24 态恒定图元数。
        return (Token::NONE, Token::NONE, 0.0);
    }
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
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
}

/// 发射经典滚动视图容器图元（不含文本字形塑形）。
#[must_use]
pub fn emit_scroll_viewer(node: u64, desc: &ScrollViewerDesc, state: ControlState) -> WidgetOutput {
    emit_scroll_viewer_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射经典滚动视图容器图元，并通过外部字形塑形回调绘制内容行文本。
#[must_use]
pub fn emit_scroll_viewer_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &ScrollViewerDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let (panel_bg, panel_border, panel_border_width) =
        scroll_card_chrome_tokens(desc.show_card_chrome, state);
    let row_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let track_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CONTROL_TRACK
    };
    let thumb_bg = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else if state.selected || pressed {
        Token::PRIMARY
    } else if hovered {
        Token::OUTLINE_STRONG
    } else {
        Token::SWITCH_THUMB_OFF
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let item_count = desc.items.len();
    let mut primitives = Vec::with_capacity(4 + item_count);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        CONTAINER_RADIUS,
        panel_bg,
        panel_border,
        panel_border_width,
        0.0,
        base_z,
    ));

    let inner_x = desc.rect.origin.x + CONTAINER_PADDING;
    let inner_y = desc.rect.origin.y + CONTAINER_PADDING;
    let inner_w = (desc.rect.width() - CONTAINER_PADDING * 2.0).max(0.0);
    let inner_h = (desc.rect.height() - CONTAINER_PADDING * 2.0).max(0.0);

    let track_w = SCROLLBAR_TRACK_WIDTH.min(inner_w);
    let content_w = (inner_w - track_w - SCROLLBAR_GAP).max(0.0);
    let total_gap = ROW_GAP * item_count.saturating_sub(1) as f32;
    let usable_h = (inner_h - total_gap).max(0.0);
    let row_h = if item_count > 0 && usable_h > 0.0 {
        (usable_h / item_count as f32).min(DEFAULT_ROW_HEIGHT)
    } else {
        DEFAULT_ROW_HEIGHT
    };

    let row_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for (index, label) in desc.items.iter().enumerate() {
        let row_y = inner_y + index as f32 * (row_h + ROW_GAP);
        let row_rect = Rect::new(inner_x, row_y, content_w, row_h);
        primitives.push(surface(row_rect, CONTAINER_RADIUS, row_bg, row_z));

        let origin = Vec2::new(
            row_rect.origin.x + 8.0,
            row_rect.origin.y + (row_h - ITEM_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(label, origin, ITEM_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

    let track_x = inner_x + inner_w - track_w;
    let track_rect = Rect::new(track_x, inner_y, track_w, inner_h);
    primitives.push(surface(track_rect, CONTAINER_RADIUS, track_bg, row_z));

    let thumb_h = (inner_h * 0.45).max(MIN_THUMB_HEIGHT).min(inner_h);
    let ratio = desc.scroll_ratio.clamp(0.0, 1.0);
    let thumb_y = inner_y + (inner_h - thumb_h).max(0.0) * ratio;
    let thumb_rect = Rect::new(track_x, thumb_y, track_w, thumb_h);
    primitives.push(surface(thumb_rect, CONTAINER_RADIUS, thumb_bg, text_z));

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CONTAINER_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [CONTAINER_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some({
            let mut node = A11yNode::new(Role::ScrollView, "Scroll viewer", desc.rect)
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

    use crate::scroll_viewer::{ScrollViewerDesc, emit_scroll_viewer};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_has_four_rows_and_zero_scroll() {
        let desc = ScrollViewerDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 132.0));
        assert_eq!(desc.items, vec!["Row 1", "Row 2", "Row 3", "Row 4"]);
        assert_eq!(desc.scroll_ratio, 0.0);
        assert!(!desc.show_card_chrome);
    }

    #[test]
    fn scroll_viewer_is_transparent_by_default_and_supports_card_chrome_opt_in() {
        use unbound_theme::Token;

        let rect = Rect::new(0.0, 0.0, 220.0, 132.0);
        let default_desc = ScrollViewerDesc::default_parity(rect);
        let default_out = emit_scroll_viewer(1, &default_desc, ControlState::default());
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
        let card_out = emit_scroll_viewer(1, &card_desc, ControlState::default());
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
        let desc = ScrollViewerDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 132.0));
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
                        counts.push(emit_scroll_viewer(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
