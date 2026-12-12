//! 带标题树视图控件（`HeaderedTreeView`）。
//!
//! 对齐 Windows Community Toolkit 8.2 `HeaderedTreeView`：在树形层级列表顶部
//! 呈现统一标题（`header`），下方按缩进层级展示可展开/折叠的树节点。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径。
const CONTAINER_RADIUS: f32 = 6.0;
/// 标题区高度。
const HEADER_HEIGHT: f32 = 24.0;
/// 节点行高。
const NODE_ROW_HEIGHT: f32 = 24.0;
/// 每级缩进宽度。
const INDENT_WIDTH: f32 = 16.0;
/// 标题字号。
const HEADER_FONT_SIZE: f32 = 13.0;
/// 节点字号。
const NODE_FONT_SIZE: f32 = 13.0;

/// 带标题树视图中的单个节点项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderedTreeItem {
    /// 节点显示文本。
    pub label: String,
    /// 缩进层级（0 为根节点）。
    pub depth: usize,
    /// 是否有子节点。
    pub has_children: bool,
    /// 是否处于展开态。
    pub expanded: bool,
}

impl HeaderedTreeItem {
    /// 创建树节点项。
    #[must_use]
    pub fn new(
        label: impl Into<String>,
        depth: usize,
        has_children: bool,
        expanded: bool,
    ) -> Self {
        Self {
            label: label.into(),
            depth,
            has_children,
            expanded,
        }
    }
}

/// 带标题树视图控件的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct HeaderedTreeViewDesc {
    /// 控件外框矩形。
    pub rect: Rect,
    /// 顶部标题文本。
    pub header: String,
    /// 可见树节点列表（已按展开状态扁平化）。
    pub items: Vec<HeaderedTreeItem>,
    /// 是否绘制外框容器。
    pub chrome: bool,
    /// 无障碍名称。
    pub label: String,
    /// 绘制深度。
    pub z: f32,
}

impl HeaderedTreeViewDesc {
    /// 创建带标题树视图描述符。
    #[must_use]
    pub fn new(rect: Rect, header: impl Into<String>, items: Vec<HeaderedTreeItem>) -> Self {
        Self {
            rect,
            header: header.into(),
            items,
            chrome: false,
            label: "HeaderedTreeView".to_owned(),
            z: 715.0,
        }
    }

    /// 设置是否绘制外框容器。
    #[must_use]
    pub const fn with_chrome(mut self, chrome: bool) -> Self {
        self.chrome = chrome;
        self
    }

    /// 与 WinUI 3 WCT `HeaderedTreeView` 1:1 像素对齐的默认样例描述符。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            "Explorer",
            vec![
                HeaderedTreeItem::new("Root", 0, true, true),
                HeaderedTreeItem::new("Child A", 1, false, false),
                HeaderedTreeItem::new("Child B", 1, false, false),
            ],
        )
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射带标题树视图图元（不含文本字形塑形）。
#[must_use]
pub fn emit_headered_tree_view(
    node: u64,
    desc: &HeaderedTreeViewDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_headered_tree_view_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射带标题树视图图元，并通过外部字形塑形回调绘制标题与节点文本。
#[must_use]
pub fn emit_headered_tree_view_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &HeaderedTreeViewDesc,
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
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let chevron_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(desc.items.len() + 3);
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
        let quads = shape(
            &desc.header,
            Vec2::new(desc.rect.origin.x + pad_x, desc.rect.origin.y + pad_y),
            HEADER_FONT_SIZE,
        );
        emit_glyphs(&quads, text_color, base_z.saturating_add(1), &mut primitives, &mut payloads);
    }

    let list_top = desc.rect.origin.y + pad_y + HEADER_HEIGHT;
    let max_y = desc.rect.origin.y + desc.rect.height() - pad_y;
    for (idx, item) in desc.items.iter().enumerate() {
        let y = list_top + idx as f32 * NODE_ROW_HEIGHT;
        if y + NODE_FONT_SIZE > max_y + 2.0 {
            break;
        }
        let x = desc.rect.origin.x + pad_x + item.depth as f32 * INDENT_WIDTH;
        let indicator_color = if item.has_children {
            chevron_color
        } else {
            Token::NONE
        };
        primitives.push(surface(
            Rect::new(x + 2.0, y + 6.0, 5.0, 5.0),
            1.5,
            indicator_color,
            base_z.saturating_add(1),
        ));
        if !item.label.is_empty() {
            let quads = shape(&item.label, Vec2::new(x + 14.0, y + 2.0), NODE_FONT_SIZE);
            emit_glyphs(&quads, text_color, base_z.saturating_add(2), &mut primitives, &mut payloads);
        }
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CONTAINER_RADIUS));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(Shape::Rect)
    });
    let a11y = Some(
        A11yNode::new(Role::Tree, desc.label.clone(), desc.rect)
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
    fn headered_tree_view_stable_shape() {
        let desc = HeaderedTreeViewDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 108.0));
        let base = emit_headered_tree_view(1, &desc, ControlState::default())
            .primitives
            .len();
        for st in [
            ControlState { phase: PointerPhase::Hovered, ..Default::default() },
            ControlState { focused: true, ..Default::default() },
            ControlState { disabled: true, ..Default::default() },
        ] {
            assert_eq!(emit_headered_tree_view(1, &desc, st).primitives.len(), base);
        }
    }
}
