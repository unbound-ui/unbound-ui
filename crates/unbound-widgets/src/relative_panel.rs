//! 相对约束布局面板（`RelativePanel`）。
//!
//! 对齐 WinUI 3 `RelativePanel`：子元素可相对面板边界（左上、右对齐、底对齐）
//! 或相对其他兄弟元素（`RightOf` / `Below`）声明位置约束。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 面板外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 子元素圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const CHILD_RADIUS: f32 = 4.0;
/// 子元素标签字号。
const CHILD_FONT_SIZE: f32 = 12.0;

/// 相对布局锚点约束。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelativeAnchor {
    /// 锚定在面板内边距左上角。
    TopLeft,
    /// 排列在指定兄弟元素右侧（顶边对齐）。
    RightOf(usize),
    /// 排列在指定兄弟元素下方（左边对齐）。
    Below(usize),
    /// 右对齐到面板内边距右边缘。
    AlignRight,
    /// 底对齐到面板内边距底边缘。
    AlignBottom,
}

/// 相对面板中的子元素描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct RelativeChild {
    /// 子元素宽度（逻辑像素）。
    pub width: f32,
    /// 子元素高度（逻辑像素）。
    pub height: f32,
    /// 相对定位锚点。
    pub anchor: RelativeAnchor,
    /// 与参考元素之间的间距（逻辑像素）。
    pub gap: f32,
    /// 子元素展示标签。
    pub label: String,
}

impl RelativeChild {
    /// 创建相对约束子元素。
    #[must_use]
    pub fn new(
        width: f32,
        height: f32,
        anchor: RelativeAnchor,
        gap: f32,
        label: impl Into<String>,
    ) -> Self {
        Self {
            width: width.max(0.0),
            height: height.max(0.0),
            anchor,
            gap: gap.max(0.0),
            label: label.into(),
        }
    }
}

/// 相对约束布局面板描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct RelativePanelDesc {
    /// 面板外框矩形。
    pub rect: Rect,
    /// 四周内边距（逻辑像素）。
    pub padding: f32,
    /// 相对约束子元素列表。
    pub children: Vec<RelativeChild>,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl RelativePanelDesc {
    /// 创建空的相对约束面板描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            padding: 6.0,
            children: Vec::new(),
            z: 100.0,
        }
    }

    /// 设置四周内边距。
    #[must_use]
    pub fn with_padding(mut self, padding: f32) -> Self {
        self.padding = padding.max(0.0);
        self
    }

    /// 替换全部子元素列表。
    #[must_use]
    pub fn with_children(mut self, children: Vec<RelativeChild>) -> Self {
        self.children = children;
        self
    }

    /// 追加单个相对约束子元素。
    #[must_use]
    pub fn add_child(mut self, child: RelativeChild) -> Self {
        self.children.push(child);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（Anchor + RightOf + Below）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect).with_padding(6.0).with_children(vec![
            RelativeChild::new(64.0, 28.0, RelativeAnchor::TopLeft, 0.0, "Anchor"),
            RelativeChild::new(72.0, 28.0, RelativeAnchor::RightOf(0), 6.0, "RightOf"),
            RelativeChild::new(142.0, 28.0, RelativeAnchor::Below(0), 6.0, "Below"),
        ])
    }
}

/// 纯数学求解相对面板中每个子元素的最终矩形。
#[must_use]
pub fn solve_relative_children(desc: &RelativePanelDesc) -> Vec<Rect> {
    let pad = desc.padding.max(0.0);
    let inner_x = desc.rect.origin.x + pad;
    let inner_y = desc.rect.origin.y + pad;
    let inner_right = (desc.rect.max().x - pad).max(inner_x);
    let inner_bottom = (desc.rect.max().y - pad).max(inner_y);

    let mut resolved: Vec<Rect> = Vec::with_capacity(desc.children.len());
    for child in &desc.children {
        let w = child.width.max(0.0);
        let h = child.height.max(0.0);
        let gap = child.gap.max(0.0);

        let (x, y) = match child.anchor {
            RelativeAnchor::TopLeft => (inner_x, inner_y),
            RelativeAnchor::RightOf(target) => match resolved.get(target) {
                Some(anchor_rect) => (anchor_rect.max().x + gap, anchor_rect.origin.y),
                None => (inner_x, inner_y),
            },
            RelativeAnchor::Below(target) => match resolved.get(target) {
                Some(anchor_rect) => (anchor_rect.origin.x, anchor_rect.max().y + gap),
                None => (inner_x, inner_y),
            },
            RelativeAnchor::AlignRight => ((inner_right - w).max(inner_x), inner_y),
            RelativeAnchor::AlignBottom => (inner_x, (inner_bottom - h).max(inner_y)),
        };

        resolved.push(Rect::new(x, y, w, h));
    }
    resolved
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射相对约束布局面板图元（不含文本字形塑形）。
#[must_use]
pub fn emit_relative_panel(
    node: u64,
    desc: &RelativePanelDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_relative_panel_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射相对约束布局面板图元，并通过外部字形塑形回调绘制子元素标签。
#[must_use]
pub fn emit_relative_panel_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &RelativePanelDesc,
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

    let child_bg = if disabled {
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
    let child_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::CONTROL_STROKE
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let child_rects = solve_relative_children(desc);
    let mut primitives = Vec::with_capacity(2 + child_rects.len());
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

    let child_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for (child, rect) in desc.children.iter().zip(child_rects.iter()) {
        primitives.push(outlined(
            *rect,
            CHILD_RADIUS,
            child_bg,
            child_border,
            1.0,
            0.0,
            child_z,
        ));
        let origin = Vec2::new(
            rect.origin.x + 6.0,
            rect.origin.y + (rect.height() - CHILD_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&child.label, origin, CHILD_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

    primitives.push(focus_ring(
        desc.rect,
        PANEL_RADIUS,
        Token::FOCUS_RING,
        2.0,
        base_z.saturating_add(3),
        state.focused && !disabled,
    ));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [PANEL_RADIUS; 4],
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Group, "RelativePanel", desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::relative_panel::{
        emit_relative_panel, solve_relative_children, RelativePanelDesc,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_places_right_of_and_below_anchor() {
        let desc = RelativePanelDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 100.0));
        let rects = solve_relative_children(&desc);
        assert_eq!(rects.len(), 3);
        assert_eq!(rects[0].origin.x, 6.0);
        assert_eq!(rects[0].origin.y, 6.0);
        assert_eq!(rects[1].origin.x, 6.0 + 64.0 + 6.0);
        assert_eq!(rects[1].origin.y, 6.0);
        assert_eq!(rects[2].origin.x, 6.0);
        assert_eq!(rects[2].origin.y, 6.0 + 28.0 + 6.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = RelativePanelDesc::default_parity(Rect::new(0.0, 0.0, 200.0, 100.0));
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
                        counts.push(emit_relative_panel(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
