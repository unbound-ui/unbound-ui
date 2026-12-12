//! 带标题条目集合控件（`HeaderedItemsControl`）。
//!
//! 对齐 Windows Community Toolkit 8.2 `HeaderedItemsControl`：在非选中集合容器顶部
//! 呈现统一标题栏（`header`），下方纵向排布条目列表（`items`）。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径。
const CONTAINER_RADIUS: f32 = 6.0;
/// 标题区高度。
const HEADER_HEIGHT: f32 = 24.0;
/// 标题字号。
const HEADER_FONT_SIZE: f32 = 13.0;
/// 条目字号。
const ITEM_FONT_SIZE: f32 = 13.0;
/// 默认行高。
const ROW_HEIGHT: f32 = 22.0;

/// 带标题条目集合控件的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct HeaderedItemsControlDesc {
    /// 控件外框矩形。
    pub rect: Rect,
    /// 顶部标题文本。
    pub header: String,
    /// 列表条目文本。
    pub items: Vec<String>,
    /// 是否绘制外框容器。
    pub chrome: bool,
    /// 无障碍名称。
    pub label: String,
    /// 绘制深度。
    pub z: f32,
}

impl HeaderedItemsControlDesc {
    /// 创建带标题条目集合控件描述符。
    #[must_use]
    pub fn new(rect: Rect, header: impl Into<String>, items: Vec<String>) -> Self {
        Self {
            rect,
            header: header.into(),
            items,
            chrome: false,
            label: "HeaderedItemsControl".to_owned(),
            z: 714.0,
        }
    }

    /// 设置是否绘制外框容器。
    #[must_use]
    pub const fn with_chrome(mut self, chrome: bool) -> Self {
        self.chrome = chrome;
        self
    }

    /// 与 WinUI 3 WCT `HeaderedItemsControl` 1:1 像素对齐的默认样例描述符。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            "Section",
            vec![
                "Item 1".to_owned(),
                "Item 2".to_owned(),
                "Item 3".to_owned(),
            ],
        )
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射带标题条目集合控件图元（不含文本字形塑形）。
#[must_use]
pub fn emit_headered_items_control(
    node: u64,
    desc: &HeaderedItemsControlDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_headered_items_control_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射带标题条目集合控件图元，并通过外部字形塑形回调绘制标题与条目文本。
#[must_use]
pub fn emit_headered_items_control_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &HeaderedItemsControlDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let bg = if !desc.chrome {
        Token::NONE
    } else if disabled {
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
    let border = if !desc.chrome {
        Token::NONE
    } else if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let header_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let item_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(4);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        CONTAINER_RADIUS,
        bg,
        border,
        if desc.chrome { 1.0 } else { 0.0 },
        0.0,
        base_z,
    ));

    let pad_x = if desc.chrome { 10.0 } else { 0.0 };
    let pad_y = if desc.chrome { 6.0 } else { 0.0 };

    if !desc.header.is_empty() {
        let hx = desc.rect.origin.x + pad_x;
        let hy = desc.rect.origin.y + pad_y;
        let quads = shape(&desc.header, Vec2::new(hx, hy), HEADER_FONT_SIZE);
        emit_glyphs(&quads, header_color, base_z.saturating_add(1), &mut primitives, &mut payloads);
    }

    let list_top = desc.rect.origin.y + pad_y + HEADER_HEIGHT;
    let max_y = desc.rect.origin.y + desc.rect.height() - pad_y;
    for (idx, item) in desc.items.iter().enumerate() {
        let y = list_top + idx as f32 * ROW_HEIGHT;
        if y + ITEM_FONT_SIZE > max_y + 2.0 {
            break;
        }
        if !item.is_empty() {
            let quads = shape(item, Vec2::new(desc.rect.origin.x + pad_x, y), ITEM_FONT_SIZE);
            emit_glyphs(&quads, item_color, base_z.saturating_add(1), &mut primitives, &mut payloads);
        }
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CONTAINER_RADIUS));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(Shape::Rect)
    });
    let a11y = Some(
        A11yNode::new(Role::List, desc.label.clone(), desc.rect)
            .with_description(desc.header.clone())
            .disabled(disabled),
    );

    WidgetOutput {
        primitives,
        payloads,
        clips: Vec::new(),
        hit,
        a11y,
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headered_items_control_stable_shape() {
        let desc = HeaderedItemsControlDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 96.0));
        let base = emit_headered_items_control(1, &desc, ControlState::default())
            .primitives
            .len();
        for st in [
            ControlState { phase: PointerPhase::Hovered, ..Default::default() },
            ControlState { focused: true, ..Default::default() },
            ControlState { disabled: true, ..Default::default() },
        ] {
            assert_eq!(
                emit_headered_items_control(1, &desc, st).primitives.len(),
                base
            );
        }
    }
}
