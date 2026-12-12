//! 自适应双栏视图（`TwoPaneView`）。
//!
//! 对齐 WinUI 3 `TwoPaneView`：依据容器可用宽高与 `min_wide_width` 阈值自动在
//! 宽屏并排（`Wide`）、纵屏上下（`Tall`）与单栏折叠（`SinglePane`）三种模式间切换。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 容器外框圆角半径（对齐 WinUI `OverlayCornerRadius = 8.0`）。
const PANEL_RADIUS: f32 = 8.0;
/// 单个面板圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const PANE_RADIUS: f32 = 4.0;
/// 外框内边距。
const PANEL_PADDING: f32 = 4.0;
/// 面板标题字号。
const PANE_FONT_SIZE: f32 = 12.0;

/// 自适应双栏视图的当前排布模式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TwoPaneViewMode {
    /// 仅展示主面板（容器尺寸不足以展开双栏）。
    SinglePane,
    /// 左右并排展示双栏。
    Wide,
    /// 上下堆叠展示双栏。
    Tall,
}

/// 自适应双栏视图描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct TwoPaneViewDesc {
    /// 视图外框矩形。
    pub rect: Rect,
    /// 主面板长度（`Wide` 模式下为宽度，`Tall` 模式下为高度）。
    pub pane1_length: f32,
    /// 触发双栏展开的最小宽度（或高度）阈值。
    pub min_wide_width: f32,
    /// 两个面板之间的间距（逻辑像素）。
    pub pane_gap: f32,
    /// 第一面板标签文本。
    pub pane1_label: String,
    /// 第二面板标签文本。
    pub pane2_label: String,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl TwoPaneViewDesc {
    /// 创建自适应双栏视图描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            pane1_length: 116.0,
            min_wide_width: 160.0,
            pane_gap: 8.0,
            pane1_label: "Pane 1".to_string(),
            pane2_label: "Pane 2".to_string(),
            z: 100.0,
        }
    }

    /// 设置主面板长度。
    #[must_use]
    pub fn with_pane1_length(mut self, length: f32) -> Self {
        self.pane1_length = length.max(0.0);
        self
    }

    /// 设置触发双栏模式的最小尺寸阈值。
    #[must_use]
    pub fn with_min_wide_width(mut self, min_width: f32) -> Self {
        self.min_wide_width = min_width.max(0.0);
        self
    }

    /// 设置双栏间距。
    #[must_use]
    pub fn with_pane_gap(mut self, gap: f32) -> Self {
        self.pane_gap = gap.max(0.0);
        self
    }

    /// 设置两个面板的展示标签。
    #[must_use]
    pub fn with_labels(
        mut self,
        pane1_label: impl Into<String>,
        pane2_label: impl Into<String>,
    ) -> Self {
        self.pane1_label = pane1_label.into();
        self.pane2_label = pane2_label.into();
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（主栏 116px，阈值 160px，间距 8px）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect)
            .with_pane1_length(116.0)
            .with_min_wide_width(160.0)
            .with_pane_gap(8.0)
            .with_labels("Pane 1", "Pane 2")
    }
}

/// 纯数学求解双栏视图的排布模式及两个面板的矩形。
#[must_use]
pub fn solve_two_pane_rects(desc: &TwoPaneViewDesc) -> (TwoPaneViewMode, Rect, Rect) {
    let inner_x = desc.rect.origin.x + PANEL_PADDING;
    let inner_y = desc.rect.origin.y + PANEL_PADDING;
    let inner_w = (desc.rect.width() - PANEL_PADDING * 2.0).max(0.0);
    let inner_h = (desc.rect.height() - PANEL_PADDING * 2.0).max(0.0);
    let gap = desc.pane_gap.max(0.0);

    if desc.rect.width() >= desc.min_wide_width && inner_w > gap {
        let p1_w = desc.pane1_length.max(0.0).min((inner_w - gap).max(0.0));
        let p2_w = (inner_w - p1_w - gap).max(0.0);
        let pane1 = Rect::new(inner_x, inner_y, p1_w, inner_h);
        let pane2 = Rect::new(inner_x + p1_w + gap, inner_y, p2_w, inner_h);
        (TwoPaneViewMode::Wide, pane1, pane2)
    } else if desc.rect.height() >= desc.min_wide_width && inner_h > gap {
        let p1_h = desc.pane1_length.max(0.0).min((inner_h - gap).max(0.0));
        let p2_h = (inner_h - p1_h - gap).max(0.0);
        let pane1 = Rect::new(inner_x, inner_y, inner_w, p1_h);
        let pane2 = Rect::new(inner_x, inner_y + p1_h + gap, inner_w, p2_h);
        (TwoPaneViewMode::Tall, pane1, pane2)
    } else {
        let pane1 = Rect::new(inner_x, inner_y, inner_w, inner_h);
        let pane2 = Rect::new(inner_x + inner_w, inner_y, 0.0, 0.0);
        (TwoPaneViewMode::SinglePane, pane1, pane2)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射自适应双栏视图图元（不含文本字形塑形）。
#[must_use]
pub fn emit_two_pane_view(node: u64, desc: &TwoPaneViewDesc, state: ControlState) -> WidgetOutput {
    emit_two_pane_view_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

/// 发射自适应双栏视图图元，并通过外部字形塑形回调绘制双栏标签。
#[must_use]
pub fn emit_two_pane_view_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &TwoPaneViewDesc,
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

    let pane1_bg = if disabled {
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
    let pane2_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_RAISED
    };
    let pane_border = if disabled {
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

    let (mode, pane1_rect, pane2_rect) = solve_two_pane_rects(desc);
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

    let pane_z = base_z.saturating_add(1);
    let text_z = base_z.saturating_add(2);

    primitives.push(outlined(
        pane1_rect,
        PANE_RADIUS,
        pane1_bg,
        pane_border,
        1.0,
        0.0,
        pane_z,
    ));

    // 单栏模式下仍保留第二面板图元并将不透明度置零，保持图元拓扑恒定。
    let mut pane2_prim = outlined(
        pane2_rect,
        PANE_RADIUS,
        pane2_bg,
        pane_border,
        1.0,
        0.0,
        pane_z,
    );
    let pane2_opacity = if mode == TwoPaneViewMode::SinglePane {
        0.0
    } else {
        1.0
    };
    pane2_prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(pane_z, pane2_opacity);
    primitives.push(pane2_prim);

    let p1_origin = Vec2::new(
        pane1_rect.origin.x + 8.0,
        pane1_rect.origin.y + (pane1_rect.height() - PANE_FONT_SIZE).max(0.0) * 0.5,
    );
    let p1_quads = shape(&desc.pane1_label, p1_origin, PANE_FONT_SIZE);
    emit_glyphs(&p1_quads, text_color, text_z, &mut primitives, &mut payloads);

    if mode != TwoPaneViewMode::SinglePane {
        let p2_origin = Vec2::new(
            pane2_rect.origin.x + 8.0,
            pane2_rect.origin.y + (pane2_rect.height() - PANE_FONT_SIZE).max(0.0) * 0.5,
        );
        let p2_quads = shape(&desc.pane2_label, p2_origin, PANE_FONT_SIZE);
        emit_glyphs(&p2_quads, text_color, text_z, &mut primitives, &mut payloads);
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
        a11y: Some(A11yNode::new(Role::Group, "TwoPaneView", desc.rect).disabled(disabled)),
        focusable: !disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::two_pane_view::{
        emit_two_pane_view, solve_two_pane_rects, TwoPaneViewDesc, TwoPaneViewMode,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn solves_wide_tall_and_single_pane_modes() {
        let wide_desc = TwoPaneViewDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 100.0));
        let (mode, p1, p2) = solve_two_pane_rects(&wide_desc);
        assert_eq!(mode, TwoPaneViewMode::Wide);
        assert_eq!(p1.width(), 116.0);
        assert!(p2.origin.x > p1.max().x);
        assert!(p2.width() > 0.0);

        let tall_desc = TwoPaneViewDesc::default_parity(Rect::new(0.0, 0.0, 120.0, 220.0));
        let (mode, p1, p2) = solve_two_pane_rects(&tall_desc);
        assert_eq!(mode, TwoPaneViewMode::Tall);
        assert_eq!(p1.height(), 116.0);
        assert!(p2.origin.y > p1.max().y);

        let single_desc = TwoPaneViewDesc::default_parity(Rect::new(0.0, 0.0, 120.0, 100.0));
        let (mode, p1, p2) = solve_two_pane_rects(&single_desc);
        assert_eq!(mode, TwoPaneViewMode::SinglePane);
        assert!(p1.width() > 0.0);
        assert_eq!(p2.width(), 0.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = TwoPaneViewDesc::default_parity(Rect::new(0.0, 0.0, 260.0, 100.0));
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
                        counts.push(emit_two_pane_view(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }
}
