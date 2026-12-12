//! 虚拟化停靠布局容器（`DockLayout`）。
//!
//! 对齐 Windows Community Toolkit `DockLayout`（用于 `ItemsRepeater` 停靠排版）：
//! 支持 `Top`、`Left`、`Right`、`Bottom` 四向停靠与末项填充（`last_child_fill`），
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

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 停靠子项圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const ITEM_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 4.0;
/// 子项标签字号（逻辑像素）。
const ITEM_FONT_SIZE: f32 = 12.0;

/// 虚拟化停靠布局的停靠边缘方向。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum DockLayoutEdge {
    /// 停靠在剩余区域顶部。
    Top,
    /// 停靠在剩余区域左侧。
    #[default]
    Left,
    /// 停靠在剩余区域右侧。
    Right,
    /// 停靠在剩余区域底部。
    Bottom,
}

/// 停靠布局中的单个子项描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct DockLayoutItem {
    /// 停靠边缘方向。
    pub edge: DockLayoutEdge,
    /// 沿停靠主轴占用的尺寸（逻辑像素）。
    pub extent: f32,
    /// 子项展示标签。
    pub label: String,
}

impl DockLayoutItem {
    /// 创建停靠布局子项。
    #[must_use]
    pub fn new(edge: DockLayoutEdge, extent: f32, label: impl Into<String>) -> Self {
        Self {
            edge,
            extent: extent.max(0.0),
            label: label.into(),
        }
    }
}

/// 虚拟化停靠布局描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct DockLayoutDesc {
    /// 布局容器外框矩形。
    pub rect: Rect,
    /// 按停靠顺序排列的子项列表。
    pub items: Vec<DockLayoutItem>,
    /// 子项之间的间距（逻辑像素）。
    pub spacing: f32,
    /// 末项是否填满剩余空间。
    pub last_child_fill: bool,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl DockLayoutDesc {
    /// 创建空的停靠布局描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            items: Vec::new(),
            spacing: 4.0,
            last_child_fill: true,
            z: 100.0,
        }
    }

    /// 设置停靠子项列表。
    #[must_use]
    pub fn with_items(mut self, items: Vec<DockLayoutItem>) -> Self {
        self.items = items;
        self
    }

    /// 设置子项间距。
    #[must_use]
    pub fn with_spacing(mut self, spacing: f32) -> Self {
        self.spacing = spacing.max(0.0);
        self
    }

    /// 设置末项是否填满剩余空间。
    #[must_use]
    pub fn with_last_child_fill(mut self, last_child_fill: bool) -> Self {
        self.last_child_fill = last_child_fill;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（适配 `220x92`，含 Top/Left/Right 与末项填充）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect)
            .with_spacing(4.0)
            .with_last_child_fill(true)
            .with_items(vec![
                DockLayoutItem::new(DockLayoutEdge::Top, 22.0, "Top"),
                DockLayoutItem::new(DockLayoutEdge::Left, 56.0, "Left"),
                DockLayoutItem::new(DockLayoutEdge::Right, 44.0, "Right"),
                DockLayoutItem::new(DockLayoutEdge::Bottom, 0.0, "Fill"),
            ])
    }
}

/// 纯数学求解停靠布局中每个子项的目标矩形。
#[must_use]
pub fn solve_dock_layout(desc: &DockLayoutDesc) -> Vec<Rect> {
    let mut rx = desc.rect.origin.x + PANEL_PADDING;
    let mut ry = desc.rect.origin.y + PANEL_PADDING;
    let mut rw = (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0);
    let mut rh = (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0);
    let gap = desc.spacing.max(0.0);
    let len = desc.items.len();

    let mut out = Vec::with_capacity(len);
    for (idx, item) in desc.items.iter().enumerate() {
        if desc.last_child_fill && idx + 1 == len {
            out.push(Rect::new(rx, ry, rw, rh));
            break;
        }
        let extent = item.extent.max(0.0);
        let rect = match item.edge {
            DockLayoutEdge::Top => {
                let h = extent.min(rh);
                let placed = Rect::new(rx, ry, rw, h);
                let step = (h + gap).min(rh);
                ry += step;
                rh = (rh - step).max(0.0);
                placed
            }
            DockLayoutEdge::Bottom => {
                let h = extent.min(rh);
                let placed = Rect::new(rx, ry + rh - h, rw, h);
                let step = (h + gap).min(rh);
                rh = (rh - step).max(0.0);
                placed
            }
            DockLayoutEdge::Left => {
                let w = extent.min(rw);
                let placed = Rect::new(rx, ry, w, rh);
                let step = (w + gap).min(rw);
                rx += step;
                rw = (rw - step).max(0.0);
                placed
            }
            DockLayoutEdge::Right => {
                let w = extent.min(rw);
                let placed = Rect::new(rx + rw - w, ry, w, rh);
                let step = (w + gap).min(rw);
                rw = (rw - step).max(0.0);
                placed
            }
        };
        out.push(rect);
    }
    out
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射停靠布局图元（不含文本字形塑形）。
#[must_use]
pub fn emit_dock_layout(node: u64, desc: &DockLayoutDesc, state: ControlState) -> WidgetOutput {
    emit_dock_layout_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射停靠布局图元，并通过外部字形塑形回调绘制子项标签。
#[must_use]
pub fn emit_dock_layout_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &DockLayoutDesc,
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

    let item_bg = if disabled {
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
    let item_border = if disabled {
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

    let rects = solve_dock_layout(desc);
    let mut primitives = Vec::with_capacity(2 + rects.len());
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

    let item_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);
    for (item, rect) in desc.items.iter().zip(rects.iter()) {
        primitives.push(outlined(
            *rect,
            ITEM_RADIUS,
            item_bg,
            item_border,
            1.0,
            0.0,
            item_z,
        ));
        let origin = Vec2::new(
            rect.origin.x + 6.0,
            rect.origin.y + (rect.height() - ITEM_FONT_SIZE).max(0.0) * 0.5,
        );
        let quads = shape(&item.label, origin, ITEM_FONT_SIZE);
        emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
    }

    primitives.push(focus_ring(
        desc.rect,
        PANEL_RADIUS,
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
                    radii: [PANEL_RADIUS; 4],
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Group, "DockLayout", desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::dock_layout::{emit_dock_layout, solve_dock_layout, DockLayoutDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn solve_dock_layout_partitions_and_fills_last_item() {
        let desc = DockLayoutDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 92.0));
        let rects = solve_dock_layout(&desc);
        assert_eq!(rects.len(), 4);
        assert_eq!(rects[0].height(), 22.0);
        assert_eq!(rects[1].width(), 56.0);
        assert_eq!(rects[2].width(), 44.0);
        assert!(rects[3].width() > 0.0);
        assert_eq!(rects[3].height(), rects[1].height());
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = DockLayoutDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 92.0));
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
                        counts.push(emit_dock_layout(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
