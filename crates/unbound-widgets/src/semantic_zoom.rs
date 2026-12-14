//! 语义缩放视图（`SemanticZoom`）。
//!
//! 对齐 WinUI 3 `SemanticZoom`：支持放大态（分组头 + 条目列表）与缩小态（分组概览瓦片）
//! 两种语义层级切换，并在 24 态下维持恒定图元数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 内部卡片圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const ITEM_RADIUS: f32 = 4.0;
/// 容器内边距（逻辑像素）。
const PANEL_PADDING: f32 = 8.0;
/// 元素间距（逻辑像素）。
const ITEM_GAP: f32 = 4.0;
/// 放大态分组头高度（逻辑像素）。
const HEADER_HEIGHT: f32 = 28.0;
/// 分组头文本字号（逻辑像素）。
const HEADER_FONT_SIZE: f32 = 14.0;
/// 列表条目文本字号（逻辑像素）。
const ITEM_FONT_SIZE: f32 = 13.0;
/// 默认单行条目高度（逻辑像素）。
const DEFAULT_ROW_HEIGHT: f32 = 28.0;

/// 语义缩放当前视图模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SemanticZoomView {
    /// 放大态：展示分组头与详细条目列表。
    #[default]
    ZoomedIn,
    /// 缩小态：展示聚合后的分组概览瓦片。
    ZoomedOut,
}

/// 语义缩放视图描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticZoomDesc {
    /// 容器外框矩形。
    pub rect: Rect,
    /// 分组标题文本。
    pub group_header: String,
    /// 分组内的条目列表。
    pub items: Vec<String>,
    /// 当前缩放视图模式。
    pub view: SemanticZoomView,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl SemanticZoomDesc {
    /// 创建语义缩放视图描述符。
    #[must_use]
    pub fn new(rect: Rect, group_header: impl Into<String>, items: Vec<String>) -> Self {
        Self {
            rect,
            group_header: group_header.into(),
            items,
            view: SemanticZoomView::ZoomedIn,
            z: 100.0,
        }
    }

    /// 设置当前缩放视图模式。
    #[must_use]
    pub fn with_view(mut self, view: SemanticZoomView) -> Self {
        self.view = view;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（`"Group A"`，2 个条目，默认 `ZoomedIn`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(
            rect,
            "Group A",
            vec!["Alpha".to_owned(), "Beta".to_owned()],
        )
        .with_view(SemanticZoomView::ZoomedIn)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射语义缩放视图图元（不含文本字形塑形）。
#[must_use]
pub fn emit_semantic_zoom(
    node: u64,
    desc: &SemanticZoomDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_semantic_zoom_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射语义缩放视图图元，并通过外部字形塑形回调绘制分组头与条目文本。
#[must_use]
pub fn emit_semantic_zoom_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &SemanticZoomDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;
    let zoomed_in = desc.view == SemanticZoomView::ZoomedIn;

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

    let header_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected || !zoomed_in {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let header_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected || !zoomed_in {
        Token::PRIMARY
    } else {
        Token::CONTROL_STROKE
    };

    let item_bg = if !zoomed_in {
        Token::NONE
    } else if disabled {
        Token::CONTROL_DISABLED_BG
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let item_border = if !zoomed_in {
        Token::NONE
    } else if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let item_count = desc.items.len();
    let mut primitives = Vec::with_capacity(3 + item_count);
    let mut payloads = Vec::new();

    let _ = (panel_bg, panel_border);
    primitives.push(outlined(
        desc.rect,
        PANEL_RADIUS,
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        base_z,
    ));

    let inner_x = desc.rect.origin.x + PANEL_PADDING;
    let inner_y = desc.rect.origin.y + PANEL_PADDING;
    let inner_w = (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0);
    let inner_h = (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0);

    let header_h = if zoomed_in {
        HEADER_HEIGHT.min(inner_h)
    } else {
        inner_h
    };
    let header_rect = Rect::new(inner_x, inner_y, inner_w, header_h);
    let slot_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);

    primitives.push(outlined(
        header_rect,
        ITEM_RADIUS,
        header_bg,
        header_border,
        1.0,
        0.0,
        slot_z,
    ));

    let header_origin = Vec2::new(
        header_rect.origin.x + 10.0,
        header_rect.origin.y + (header_h - HEADER_FONT_SIZE).max(0.0) * 0.5,
    );
    let header_quads = shape(&desc.group_header, header_origin, HEADER_FONT_SIZE);
    emit_glyphs(
        &header_quads,
        text_color,
        text_z,
        &mut primitives,
        &mut payloads,
    );

    let list_top = inner_y + header_h + ITEM_GAP;
    let total_gap = ITEM_GAP * item_count.saturating_sub(1) as f32;
    let avail_h = (inner_h - header_h - ITEM_GAP - total_gap).max(0.0);
    let row_h = if item_count > 0 && avail_h > 0.0 {
        (avail_h / item_count as f32).min(DEFAULT_ROW_HEIGHT)
    } else {
        DEFAULT_ROW_HEIGHT
    };

    for (index, label) in desc.items.iter().enumerate() {
        let item_rect = if zoomed_in {
            Rect::new(
                inner_x,
                list_top + index as f32 * (row_h + ITEM_GAP),
                inner_w,
                row_h,
            )
        } else {
            Rect::ZERO
        };
        primitives.push(outlined(
            item_rect,
            ITEM_RADIUS,
            item_bg,
            item_border,
            1.0,
            0.0,
            slot_z,
        ));
        if zoomed_in {
            let origin = Vec2::new(
                item_rect.origin.x + 10.0,
                item_rect.origin.y + (row_h - ITEM_FONT_SIZE).max(0.0) * 0.5,
            );
            let quads = shape(label, origin, ITEM_FONT_SIZE);
            emit_glyphs(&quads, text_color, text_z, &mut primitives, &mut payloads);
        }
    }

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, PANEL_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [PANEL_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(
                Role::Region,
                if desc.group_header.trim().is_empty() {
                    "Semantic zoom".to_owned()
                } else {
                    desc.group_header.clone()
                },
                desc.rect,
            )
            .clickable()
            .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::semantic_zoom::{emit_semantic_zoom, SemanticZoomDesc, SemanticZoomView};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_starts_zoomed_in() {
        let desc = SemanticZoomDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 120.0));
        assert_eq!(desc.group_header, "Group A");
        assert_eq!(desc.items, vec!["Alpha", "Beta"]);
        assert_eq!(desc.view, SemanticZoomView::ZoomedIn);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = SemanticZoomDesc::default_parity(Rect::new(0.0, 0.0, 220.0, 120.0));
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
                        counts.push(emit_semantic_zoom(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");

        let zoomed_out = desc.with_view(SemanticZoomView::ZoomedOut);
        let output = emit_semantic_zoom(1, &zoomed_out, ControlState::default());
        assert_eq!(output.primitives.len(), counts[0]);
    }
}
